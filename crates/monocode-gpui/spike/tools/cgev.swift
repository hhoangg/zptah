// Real WindowServer input via CGEventPost (needs Accessibility/post-event permission).
// Coordinates are global top-left points.  Usage:
//   cgev move X Y | click X Y [right] | scroll X Y DY | type TEXT | esc | front | hit X Y
import Cocoa
func post(_ e: CGEvent?) { e?.post(tap: .cghidEventTap); Thread.sleep(forTimeInterval: 0.03) }
func move(_ x: Double, _ y: Double) {
    // a few intermediate moves so hover/tracking sees a real path
    let cur = CGEvent(source: nil)!.location
    for i in 1...6 {
        let p = CGPoint(x: cur.x + (x - cur.x) * Double(i) / 6, y: cur.y + (y - cur.y) * Double(i) / 6)
        post(CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: p, mouseButton: .left))
    }
}
let a = CommandLine.arguments
func d(_ i: Int) -> Double { Double(a[i])! }
switch a[1] {
case "move": move(d(2), d(3))
case "click":
    move(d(2), d(3))
    let right = a.count > 4 && a[4] == "right"
    let p = CGPoint(x: d(2), y: d(3))
    let (dn, up, b): (CGEventType, CGEventType, CGMouseButton) = right ? (.rightMouseDown, .rightMouseUp, .right) : (.leftMouseDown, .leftMouseUp, .left)
    post(CGEvent(mouseEventSource: nil, mouseType: dn, mouseCursorPosition: p, mouseButton: b))
    post(CGEvent(mouseEventSource: nil, mouseType: up, mouseCursorPosition: p, mouseButton: b))
case "scroll":
    move(d(2), d(3))
    for _ in 0..<10 { post(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(d(4)), wheel2: 0, wheel3: 0)) }
case "type":
    for ch in a[2] {
        let s = String(ch)
        let e = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: true)!
        var u = Array(s.utf16); e.keyboardSetUnicodeString(stringLength: u.count, unicodeString: &u); post(e)
        let up = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: false)!
        up.keyboardSetUnicodeString(stringLength: u.count, unicodeString: &u); post(up)
    }
case "esc":
    post(CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: true)); post(CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: false))
case "front":
    print(NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "?")
default: break
}
