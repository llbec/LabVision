// COCO keypoints are anatomical left/right. All published coordinates use the source JPEG.
use super::*;
use serde::{Deserialize, Serialize};
type Point = [f32; 3];
type Rect = [f32; 4];

#[derive(Serialize, Deserialize, Clone)]
pub struct Arm {
    elbow: Option<Point>,
    wrist: Option<Point>,
    pub(crate) crop: Option<Rect>,
    reason: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct Body {
    bbox: Rect,
    person: Option<usize>,
    pub(crate) arms: [Arm; 2],
}
#[derive(Serialize, Deserialize)]
pub struct Poses {
    pub bodies: Vec<Body>,
    pub inference_ms: u32,
}
fn area(b: Rect) -> f32 {
    (b[2] - b[0]).max(0.) * (b[3] - b[1]).max(0.)
}
fn intersection(a: Rect, b: Rect) -> f32 {
    area([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ])
}
fn matches(a: Rect, b: Rect) -> bool {
    let common = intersection(a, b);
    common > 0.35 * (area(a) + area(b) - common)
}
impl Poses {
    pub fn associate(&mut self, people: &[Detection]) {
        // Reject non-unique associations rather than guessing which person owns a hand.
        for i in 0..self.bodies.len() {
            let body = &self.bodies[i];
            let ids: Vec<_> = people
                .iter()
                .filter(|d| matches(d.bbox, body.bbox))
                .collect();
            if let [d] = ids.as_slice()
                && self
                    .bodies
                    .iter()
                    .filter(|other| matches(other.bbox, d.bbox))
                    .count()
                    == 1
            {
                self.bodies[i].person = Some(d.id);
            }
        }
        let crops: Vec<_> = self
            .bodies
            .iter()
            .flat_map(|b| b.arms.iter().filter_map(|a| a.crop))
            .collect();
        for body in &mut self.bodies {
            for arm in &mut body.arms {
                let Some(r) = arm.crop else { continue };
                let ambiguous = body.person.is_none()
                    || people.iter().any(|d| {
                        Some(d.id) != body.person && intersection(r, d.bbox) > 0.5 * area(r)
                    });
                let duplicate = crops
                    .iter()
                    .filter(|&&other| intersection(r, other) > 0.5 * area(r).min(area(other)))
                    .count()
                    > 1;
                if ambiguous || duplicate {
                    arm.crop = None;
                    arm.reason = Some(
                        if ambiguous {
                            "人员归属不明"
                        } else {
                            "手部区域重叠"
                        }
                        .into(),
                    );
                }
            }
        }
    }
}
fn arm(elbow: Option<Point>, wrist: Option<Point>, bounds: Rect) -> Arm {
    let mut a = Arm {
        elbow,
        wrist,
        crop: None,
        reason: None,
    };
    let (Some(e), Some(w)) = (elbow, wrist) else {
        a.reason = Some(
            if wrist.is_none() {
                "手腕不可见"
            } else {
                "手肘不可见"
            }
            .into(),
        );
        return a;
    };
    let dx = w[0] - e[0];
    let dy = w[1] - e[1];
    let length = dx.hypot(dy);
    // Estimate palm center along the forearm; this is not a measured hand outline.
    let x = w[0] + 0.32 * dx;
    let y = w[1] + 0.32 * dy;
    let h = length * 0.60;
    let r = [
        (x - h).floor(),
        (y - h).floor(),
        (x + h).ceil(),
        (y + h).ceil(),
    ];
    if length < 10. {
        a.reason = Some("前臂投影过短".into())
    } else if r[0] < bounds[0] || r[1] < bounds[1] || r[2] > bounds[2] || r[3] > bounds[3] {
        a.reason = Some("超出检测区域".into())
    } else {
        a.crop = Some(r)
    }
    a
}
pub(super) fn parse(
    shape: &[i64],
    data: &[f32],
    threshold: u8,
    t: &Transform,
) -> Result<Vec<Body>> {
    let [1, 56, n] = *shape else {
        return Err("unexpected pose output".into());
    };
    if n <= 0 || n > 100_000 {
        return Err("invalid pose output size".into());
    }
    let n = n as usize;
    let bounds = [
        t.axis(0., 0),
        t.axis(0., 1),
        t.axis(SIZE as f32, 0),
        t.axis(SIZE as f32, 1),
    ];
    Ok(candidates(data, n, threshold, 56)?
        .into_iter()
        .filter_map(|p| {
            let bbox = t.project(p)?;
            let point = |k: usize| {
                let index = (5 + 3 * k) * n + p.index;
                let (x, y, c) = (data[index], data[index + n], data[index + 2 * n]);
                if !(0.5..=1.).contains(&c) || !x.is_finite() || !y.is_finite() {
                    return None;
                }
                let (x, y) = (t.axis(x, 0), t.axis(y, 1));
                (x > bounds[0] && y > bounds[1] && x < bounds[2] && y < bounds[3])
                    .then_some([x, y, c])
            };
            Some(Body {
                bbox,
                person: None,
                arms: [
                    arm(point(7), point(9), bounds),
                    arm(point(8), point(10), bounds),
                ],
            })
        })
        .collect())
}
pub(super) fn detect(session: &mut Session, jpeg: &[u8], roi: Roi, threshold: u8) -> Result<Poses> {
    let (rgb, t) = preprocess(jpeg, roi)?;
    let input = Tensor::from_array(([1, 3, SIZE, SIZE], rgb))?;
    let start = Instant::now();
    let out = session.run(ort::inputs![input])?;
    let inference_ms = start.elapsed().as_millis() as u32;
    let (shape, data) = out[0].try_extract_tensor::<f32>()?;
    Ok(Poses {
        bodies: parse(shape, data, threshold, &t)?,
        inference_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_channels_use_original_roi_and_survive_nms() {
        let t = Transform::new([2560, 1440], [1280, 720], Roi([2500, 2500, 7500, 7500]));
        let mut data = [0.; 112];
        for i in 0..2 {
            for (k, v) in [320., 320., 240., 320., 0.6].into_iter().enumerate() {
                data[2 * k + i] = v
            }
        }
        data[9] = 0.9;
        for (k, x, y, score) in [
            (7, 300., 300., 0.9),
            (9, 320., 340., 0.93),
            (10, 315., 350., 0.1),
        ] {
            for (j, v) in [x, y, score].into_iter().enumerate() {
                data[(5 + k * 3 + j) * 2 + 1] = v
            }
        }
        let bodies = parse(&[1, 56, 2], &data, 40, &t).unwrap();
        assert_eq!(bodies.len(), 1);
        let arms = &bodies[0].arms;
        assert_eq!(arms[0].wrist, Some([1280., 760., 0.93]));
        assert!(arms[0].crop.is_some());
        assert!(arms[1].crop.is_none());
        assert!(parse(&[1, 84, 2], &data, 40, &t).is_err());
    }
    #[test]
    fn reject_ambiguous_and_partial_hands() {
        let bbox = [0., 0., 200., 200.];
        let hand = arm(Some([50., 50., 0.9]), Some([90., 90., 0.8]), bbox);
        assert!(hand.crop.is_some());
        assert!(
            arm(Some([50., 50., 0.9]), Some([5., 5., 0.8]), bbox)
                .crop
                .is_none()
        );
        let p = Detection {
            id: 3,
            bbox,
            confidence: 0.9,
        };
        let mut poses = Poses {
            inference_ms: 1,
            bodies: vec![Body {
                bbox,
                person: None,
                arms: [hand.clone(), hand.clone()],
            }],
        };
        poses.associate(std::slice::from_ref(&p));
        assert_eq!(poses.bodies[0].person, Some(3));
        assert!(poses.bodies[0].arms.iter().all(|a| a.crop.is_none()));
        poses.bodies[0] = Body {
            bbox,
            person: None,
            arms: [hand, arm(None, None, bbox)],
        };
        poses.associate(&[p.clone(), Detection { id: 4, ..p }]);
        assert!(poses.bodies[0].person.is_none());
        assert!(poses.bodies[0].arms[0].crop.is_none());
    }
}
