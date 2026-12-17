use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Policy {
    pub enabled: bool,
    trigger: u32,
    recovery: u32,
    absence_seconds: u64,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: false,
            trigger: 2,
            recovery: 3,
            absence_seconds: 15,
        }
    }
}
impl Policy {
    pub fn validate(&self) -> Result<(), Failure> {
        if !(1..=100).contains(&self.trigger)
            || !(1..=100).contains(&self.recovery)
            || !(1..=3600).contains(&self.absence_seconds)
        {
            return Err(invalid("确认次数应为 1–100，无人时间为 1–3600 秒"));
        }
        Ok(())
    }
}

pub(super) fn decision(status: &str, activity: &str, basis: &str) -> &'static str {
    if status == "worn" {
        return "safe";
    }
    if basis.trim().is_empty() {
        return "review";
    }
    match (status, activity) {
        ("bare" | "unknown", "computer") => "exempt",
        ("bare", "experiment" | "mixed" | "other") => "violation",
        _ => "review",
    }
}

#[derive(Default)]
pub(super) struct Tracker {
    sequence: u64,
    active: Option<Instant>,
    started_ms: u64,
    last_violation_ms: u64,
    hits: u64,
    pending: u32,
    restoring: u32,
    last: Option<Instant>,
    absent: Option<Instant>,
    state: &'static str,
    closed: Option<&'static str>,
}
impl Tracker {
    pub fn view(&self, p: &Policy) -> Value {
        json!({"policy":p,"state":self.state,"id":self.sequence,"active":self.active.is_some(),
            "duration":self.active.map(|t|t.elapsed().as_secs()),"started_ms":self.started_ms,
            "last_violation_ms":self.last_violation_ms,"hits":self.hits,"pending":self.pending,
            "restoring":self.restoring,"closed":self.closed})
    }
    pub fn reset_scope(&mut self) {
        *self = Self {
            sequence: self.sequence,
            ..Self::default()
        };
    }
    pub fn interrupt(&mut self) {
        self.pending = 0;
        self.restoring = 0;
        self.absent = None;
        self.state = "waiting";
    }
    pub fn close(&mut self, reason: &'static str) {
        if self.active.take().is_some() {
            tracing::info!(alert_id = self.sequence, reason, "alert ended");
            self.closed = Some(reason);
        }
        self.interrupt();
    }
    pub fn local(&mut self, p: &Policy, at: Instant, count: Option<u32>) {
        match count {
            None => self.interrupt(),
            Some(0) => {
                let start = *self.absent.get_or_insert(at);
                self.pending = 0;
                self.restoring = 0;
                if self.active.is_some()
                    && at.saturating_duration_since(start) >= Duration::from_secs(p.absence_seconds)
                {
                    self.close("人员离开");
                }
                self.state = "empty";
            }
            Some(_) => {
                self.absent = None;
                if self.state == "empty" {
                    self.state = "waiting"
                }
            }
        }
    }
    pub fn observe(&mut self, p: &Policy, at: Instant, ms: u64, people: &[Value]) {
        if !p.enabled || self.last.is_some_and(|prev| at <= prev) {
            return;
        }
        self.last = Some(at);
        if people.iter().any(|a| a["decision"] == "violation") {
            self.restoring = 0;
            self.state = "violation";
            if self.active.is_none() {
                self.pending += 1;
                if self.pending < p.trigger {
                    return;
                }
                self.sequence += 1;
                self.active = Some(Instant::now());
                self.started_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                self.hits = self.pending as u64 - 1;
                self.pending = 0;
                self.closed = None;
                tracing::warn!(alert_id = self.sequence, "glove alert triggered");
            }
            self.hits += 1;
            self.last_violation_ms = ms;
        } else if !people.is_empty()
            && people
                .iter()
                .all(|a| matches!(a["decision"].as_str(), Some("safe" | "exempt")))
        {
            self.pending = 0;
            if self.active.is_some() {
                self.restoring += 1;
                if self.restoring >= p.recovery {
                    self.close(if people.iter().any(|a| a["decision"] == "exempt") {
                        "全员合规或豁免"
                    } else {
                        "全员已佩戴"
                    });
                }
            }
            self.state = "safe";
        } else {
            self.interrupt();
            self.state = "review";
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activity_requires_evidence() {
        assert_eq!(decision("bare", "computer", "键盘输入"), "exempt");
        assert_eq!(decision("bare", "computer", ""), "review");
        assert_eq!(decision("bare", "mixed", "同时实验"), "violation");
        assert_eq!(decision("bare", "unknown", "遮挡"), "review");
        assert_eq!(decision("unknown", "other", "路过"), "review");
    }
    #[test]
    fn policy_defaults_and_validation() {
        let mut p: Policy = serde_json::from_str("{}").unwrap();
        assert!(!p.enabled);
        assert!(p.validate().is_ok());
        p.enabled = true;
        assert!(p.validate().is_ok());
        p.trigger = 0;
        assert!(p.validate().is_err());
    }
    #[test]
    fn interrupted_evidence_and_scope_change() {
        let mut t = Tracker::default();
        let p = Policy {
            enabled: true,
            ..Default::default()
        };
        let at = Instant::now();
        let hits = [
            json!({"decision":"violation"}),
            json!({"decision":"review"}),
        ];
        t.observe(&Policy::default(), at, 0, &hits);
        assert_eq!(t.pending, 0);
        for s in [1, 3, 4] {
            t.observe(&p, at + Duration::from_secs(s), s, &hits);
            if s == 1 {
                t.observe(
                    &p,
                    at + Duration::from_secs(2),
                    2,
                    &[json!({"decision":"review"})],
                );
            }
            if s == 3 {
                assert!(t.active.is_none());
            }
        }
        assert!(t.active.is_some());
        t.interrupt();
        assert!(t.active.is_some());
        t.reset_scope();
        assert!(t.active.is_none());
        assert_eq!(t.sequence, 1);
    }
    #[test]
    fn merge_and_recover() {
        let p = Policy {
            enabled: true,
            ..Default::default()
        };
        let mut t = Tracker::default();
        let at = Instant::now();
        let feed = |t: &mut Tracker, s: u64, d: &str| {
            t.observe(
                &p,
                at + Duration::from_secs(s),
                s,
                &[json!({"decision":"exempt"}), json!({"decision":d})],
            )
        };
        for s in [0, 0] {
            feed(&mut t, s, "violation")
        }
        assert_eq!(t.pending, 1);
        feed(&mut t, 30, "violation");
        assert!(t.active.is_some());
        feed(&mut t, 24, "violation");
        feed(&mut t, 35, "review");
        feed(&mut t, 40, "safe");
        feed(&mut t, 45, "violation");
        assert_eq!((t.sequence, t.hits, t.restoring), (1, 3, 0));
        for s in [50, 55, 60] {
            feed(&mut t, s, "safe")
        }
        assert_eq!(t.closed, Some("全员合规或豁免"));
        for s in [65, 70] {
            feed(&mut t, s, "violation")
        }
        assert_eq!(t.sequence, 2);
        for (s, n) in [(71, Some(0)), (82, None), (84, Some(0)), (98, Some(0))] {
            t.local(&p, at + Duration::from_secs(s), n)
        }
        assert!(t.active.is_some());
        t.local(&p, at + Duration::from_secs(99), Some(0));
        assert_eq!(t.closed, Some("人员离开"));
    }
}
