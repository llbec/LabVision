#!/bin/sh
set -eu
cd "$(dirname "$0")"
[ -x ./lab-vision ] || chmod u+x ./lab-vision
exec ./lab-vision
