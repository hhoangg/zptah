#!/bin/zsh
# Real WindowServer input (CGEventPost) against a live spike. Needs Accessibility. Hands off the mouse.
cd "${0:A:h}/.."
C=${CGEV:-/tmp/spk/cgev}; R=target/release/agent-dock-spike
OUT=${OUT:-/tmp/spk/real}; mkdir -p $OUT
run_mode() { # mode key seats secs
  $R --scenario live --mode $1 --key $2 --seats $3 --secs $4 > $OUT/live-$1-$2-$3.txt 2>&1 &
  PID=$!; sleep 3
}
X=1770; Y0=362   # mode c seat column (dock at right edge, 12 seats, 44 px)
EX=1650          # empty dock area for modes a/b
for key in vendor fallback; do
  run_mode c $key 12 25
  echo "front before: $($C front)" >> $OUT/live-c-$key-12.txt
  $C click $X $((Y0+44*2)); sleep 1
  echo "front after click: $($C front)" >> $OUT/live-c-$key-12.txt
  $C type "abc"; sleep 0.5
  echo "front after typing: $($C front)" >> $OUT/live-c-$key-12.txt
  $C click $X $((Y0+44*5)); sleep 1; $C type "de"; sleep 0.5      # second seat while open
  $C move $X $((Y0+44*7)); sleep 0.8                                # hover card
  $C click $X $((Y0+44*3)) right; sleep 1.0                          # NSMenu opens (blocks main thread)
  $C esc; sleep 0.8; $C type "f"; sleep 0.5                          # Esc closes, next key to panel
  $C click $X $((Y0+44*3)) right; sleep 1.0
  $C click 1300 600; sleep 0.8; $C type "g"; sleep 0.5               # outside click closes
  kill $PID 2>/dev/null; wait $PID 2>/dev/null
done
# click-through A and B: seat click must reach the dock, empty-area click must reach TARGET
for m in a b; do
  run_mode $m vendor 12 20
  $C click 1770 362; sleep 0.8
  $C click $EX 450; sleep 0.8
  $C move 1770 500; sleep 0.3; $C click 1770 500; sleep 0.8
  kill $PID 2>/dev/null; wait $PID 2>/dev/null
done
# scroll on a 30 seat column
run_mode c vendor 30 12
$C scroll $X 500 -20; sleep 6.5
kill $PID 2>/dev/null; wait $PID 2>/dev/null
echo "== results $OUT"
for f in $OUT/live-*.txt; do echo "--- $f"; grep -hE '^front|dock got|KEY: (panel|dock|ghost|card)|PANEL got|HOVER CARD|MENU|STATE menu|TARGET|LIVE' $f | cut -c1-190; done
