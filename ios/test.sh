#!/bin/bash
# Runs the simulator build on a simulated iPhone, presses through it, and leaves pictures in target/ios-test.
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=target/ios-test; rm -rf $OUT; mkdir -p $OUT
ID=$(xcrun simctl list devices available -j | python3 -c "
import json,sys
d=json.load(sys.stdin)['devices']
print([x['udid'] for r in sorted(d) if 'iOS' in r for x in d[r] if x['name'].startswith('iPhone') and 'SE' not in x['name']][-1])")
xcrun simctl list devices | grep $ID
xcrun simctl boot $ID; xcrun simctl bootstatus $ID | tail -1
xcrun simctl install $ID "target/ios/Snake Engine.app"
export SIMCTL_CHILD_SNAKE_TAPS="${TAPS:-}"
xcrun simctl launch --console-pty $ID com.snakeengine.editor > $OUT/log.txt 2>&1 &
WANT=$(( $(tr -cd ';' <<< "${TAPS:-}" | wc -c) + 1 ))
[ -n "${TAPS:-}" ] || WANT=0
# The simulator can take minutes to show the app, so wait for the taps and not for a fixed time.
left=6
for i in $(seq -w 150); do
  sleep 4; xcrun simctl io $ID screenshot --type=jpeg $OUT/$i.jpg 2>/dev/null
  [ "$(grep -c "^tap" $OUT/log.txt)" -lt $WANT ] || left=$((left - 1))
  [ $left -gt 0 ] || break
done
cat $OUT/log.txt
xcrun simctl spawn $ID launchctl list | grep com.snakeengine.editor || { echo "The app is not running any more."; exit 1; }
[ $WANT = 0 ] || [ "$(grep -c "^tap" $OUT/log.txt)" = $WANT ] || { echo "Not every tap happened, so the app may be stuck."; exit 1; }
# Taps alone prove nothing: the app must have gone through these screens.
if [ -n "${EXPECT:-}" ]; then
  GOT=$(sed -n 's/^screen //p; s/^picker /picker-/p' $OUT/log.txt | xargs)
  [ "$GOT" = "$EXPECT" ] || { echo "Expected the screens '$EXPECT' but got '$GOT'."; exit 1; }
fi
if grep -q "^ERROR\|panicked" $OUT/log.txt; then echo "The app reported an error."; exit 1; fi
