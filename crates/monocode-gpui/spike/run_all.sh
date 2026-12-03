#!/bin/zsh
# Agent Dock phase 0 spike: runs every automated check and prints a summary.
# Run it on an UNLOCKED, awake Mac, with another app (for example a browser) frontmost and the
# built-in display on. Takes about 15 minutes (QUICK=1: about 5). Do not touch the mouse or keyboard
# while it runs: it warps the pointer and measures CPU.
set -u
cd "${0:A:h}/.."
OUT=${OUT:-/tmp/agent-dock-spike/results-$(date +%H%M%S)}
TOOLS=$OUT/tools
mkdir -p $TOOLS
for t in winlist fsdetect fsfake lock; do
  [ -f spike/tools/$t.swift ] && swiftc -O spike/tools/$t.swift -o $TOOLS/$t 2>/dev/null
done
export SPIKE_TOOLS=$TOOLS
cargo build --locked --release --bin agent-dock-spike 2>&1 | grep -E '^error|Finished'
R=target/release/agent-dock-spike
S=${SECS:-60}; I=${IDLE_SECS:-120}
[ -n "${QUICK:-}" ] && S=15 && I=30
run() { name=$1; shift; echo "== $name"; $R "$@" > $OUT/$name.txt 2>&1; cp /tmp/agent-dock-spike/${SCEN}.log $OUT/$name.log 2>/dev/null; }
for m in a b c; do SCEN=clickthru; run clickthru-$m --scenario clickthru --mode $m; done
for k in vendor fallback; do SCEN=keys; run keys-$k --scenario keys --mode c --key $k; done
SCEN=keyhold; run keyhold --scenario keyhold --mode c --key vendor
for a in ghost fade resize; do SCEN=anim; run anim-$a --scenario anim --mode c --anim $a; done
for cfg in off on excluded; do SCEN=c8; run c8-$cfg --scenario c8 --c8 $cfg --secs $S; done
SCEN=idle; run idle --scenario idle --seats 12 --secs $I
SCEN=working; run working --scenario working --seats 12 --secs $S
SCEN=capture; run capture --scenario capture --mode c
echo "== fullscreen detection (fake covering window)"
$TOOLS/fsdetect 0 > $OUT/fs-before.txt
$TOOLS/fsfake 6 & sleep 2; $TOOLS/fsdetect 0 > $OUT/fs-during.txt; wait
$TOOLS/fsdetect 0 > $OUT/fs-after.txt
echo; echo "================ SUMMARY ($OUT)"
echo "session lock (must be false):"; grep -h SESSION $OUT/clickthru-c.txt
echo "-- click-through"; grep -hE 'hit-test|A: set|injected' $OUT/clickthru-*.txt | cut -c1-200
echo "-- keys"; grep -h 'KEYS SUMMARY' $OUT/keys-*.txt; grep -hE 'KEY:|STATE' $OUT/keys-vendor.txt | cut -c1-170
echo "-- keyhold"; grep -h KEYHOLD $OUT/keyhold.txt
echo "-- anim"; for a in ghost fade resize; do grep -h 'ANIM TOTAL' $OUT/anim-$a.txt | cut -c1-400; done
echo "-- c8"; grep -h 'C8 CPU' $OUT/c8-*.txt
echo "-- cpu"; grep -h 'CPU ' $OUT/idle.txt $OUT/working.txt | grep -v C8
echo "-- capture"; grep -h CAPTURE $OUT/capture.txt
echo "-- fullscreen"; cat $OUT/fs-before.txt $OUT/fs-during.txt $OUT/fs-after.txt
