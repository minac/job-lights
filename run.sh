#!/bin/bash
# build: release build plus target/JobLights.app
# install: build, then copy the app to ~/Applications
# dev: run from source
# demo: run with made-up rows (no real jobs read)
# test: unit, integration and property tests
# check: what CI runs (format, clippy with warnings as errors, tests)
set -euo pipefail
cd "$(dirname "$0")"

APP=target/JobLights.app
DEST="$HOME/Applications/JobLights.app"

bundle() {
  cargo build --release
  rm -rf "$APP"
  mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
  cp target/release/job-lights "$APP/Contents/MacOS/JobLights"
  cp packaging/Info.plist "$APP/Contents/Info.plist"
  cp packaging/AppIcon.icns "$APP/Contents/Resources/"
  codesign --force --sign - "$APP" >/dev/null
  echo "built $APP"
}

case "${1:-}" in
build) bundle ;;
install)
  bundle
  mkdir -p "$HOME/Applications"
  rm -rf "$DEST"
  cp -R "$APP" "$DEST"
  echo "installed $DEST"
  ;;
dev) cargo run ;;
demo) JOB_LIGHTS_DEMO=1 cargo run ;;
test) cargo test ;;
check)
  cargo fmt --check
  cargo clippy --all-targets -- -D warnings
  cargo test
  ;;
*)
  echo "usage: ./run.sh build|install|dev|demo|test|check" >&2
  exit 2
  ;;
esac
