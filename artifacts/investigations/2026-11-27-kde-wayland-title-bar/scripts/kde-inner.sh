#!/bin/bash
# Runs inside the session bus. See kde-check.sh.
OUT=$1; BIN=$2
export PATH=$HOME/.cargo/bin:$HOME/.bun/bin:$PATH
cat > /home/boxd/inside.sh <<IN
#!/bin/bash
# Started by KWin with WAYLAND_DISPLAY and DISPLAY (Xwayland) set.
echo "inside: WAYLAND_DISPLAY=\$WAYLAND_DISPLAY DISPLAY=\$DISPLAY" > $OUT/inside.txt
xterm -geometry 80x10+40+40 -title control-xterm &
cd /home/boxd/pk && GDK_BACKEND=wayland bun run dev:demo -- --first-run --fresh --backend $BIN > $OUT/demo.log 2>&1
IN
chmod +x /home/boxd/inside.sh
kwin_wayland --x11-display :99 --width 1800 --height 1100 --socket wayland-kde --xwayland /home/boxd/inside.sh > $OUT/kwin.log 2>&1 &
for i in $(seq 1 900); do grep -q 'PathKeep demo is ready' $OUT/demo.log 2>/dev/null && break; sleep 1; done
sleep 25
n=0
# KWin's view of the PathKeep window, printed into kwin.log and copied to windows.txt.
state() {
  n=$((n+1))
  cat > /tmp/w$n.js <<JS
workspace.clientList().forEach(function (c) {
  if (c.caption !== 'PathKeep') return;
  print('STATE $1: noBorder=' + c.noBorder + ' frame=' + c.frameGeometry.x + ',' + c.frameGeometry.y + ' ' +
    c.frameGeometry.width + 'x' + c.frameGeometry.height);
});
JS
  id=$(qdbus org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript /tmp/w$n.js w$n)
  echo "script $1: id=$id start=$(qdbus org.kde.KWin /Scripting org.kde.kwin.Scripting.start 2>&1)"
  sleep 2
  grep "STATE $1:" $OUT/kwin.log | tail -1 >> $OUT/windows.txt
}
geom() { local l; l=$(grep "STATE $1:" $OUT/windows.txt | tail -1); X=$(echo "$l" | sed -E 's/.*frame=([0-9-]+),.*/\1/'); Y=$(echo "$l" | sed -E 's/.*frame=[0-9-]+,([0-9-]+) .*/\1/'); W=$(echo "$l" | sed -E 's/.* ([0-9]+)x[0-9]+$/\1/'); H=$(echo "$l" | sed -E 's/.*x([0-9]+)$/\1/'); }
press() { xdotool mousemove "$1" "$2"; sleep 0.3; xdotool mousedown 1; sleep 0.06; xdotool mouseup 1; sleep 2; }
export DISPLAY=:99
state start; import -window root $OUT/1-start.png
geom start
press $((X + W - 66)) $((Y + 16)); state "after-maximize-button"; import -window root $OUT/2-maximized.png
geom "after-maximize-button"
press $((X + W - 66)) $((Y + 16)); state "after-maximize-button-again"
geom "after-maximize-button-again"
xdotool mousemove $((X + W - 2)) $((Y + H - 2)); sleep 0.4; xdotool mousedown 1; sleep 0.3
xdotool mousemove_relative -- 40 30; sleep 0.2; xdotool mousemove_relative -- 40 30; sleep 0.3; xdotool mouseup 1; sleep 2
state "after-corner-drag-80x60"; import -window root $OUT/3-resized.png
grep -E 'error|Error' $OUT/kwin.log | grep -v xkbcomp | head -5 > $OUT/kwin-errors.txt
