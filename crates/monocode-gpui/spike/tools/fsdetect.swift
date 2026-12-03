// Spike item 4: another app's full screen on a display, from CGWindowListCopyWindowInfo only.
// Signals (no Screen Recording permission: names are not read, only owner pid, layer and bounds):
//   S1: a layer-0 window of another process whose bounds equal a whole display.
//   S2: the menu bar window (layer 24, owner Window Server, at the display's top) is absent.
import Cocoa
let myPid = Int(ProcessInfo.processInfo.processIdentifier)
func scan() -> String {
    guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] else { return "no list" }
    var out: [String] = []
    for screen in NSScreen.screens {
        let f = screen.frame
        let primaryH = NSScreen.screens[0].frame.height
        let top = primaryH - (f.origin.y + f.height) // CG coordinates
        var s1 = false, s1owner = ""
        var menubar = false
        for w in list {
            let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
            let x = (b["X"] as? Double) ?? 0, y = (b["Y"] as? Double) ?? 0
            let ww = (b["Width"] as? Double) ?? 0, hh = (b["Height"] as? Double) ?? 0
            let layer = (w[kCGWindowLayer as String] as? Int) ?? -1
            let pid = (w[kCGWindowOwnerPID as String] as? Int) ?? -1
            let owner = (w[kCGWindowOwnerName as String] as? String) ?? ""
            if layer == 0 && pid != myPid && abs(x - f.origin.x) < 1 && abs(y - top) < 1 && abs(ww - f.width) < 1 && abs(hh - f.height) < 1 {
                s1 = true; s1owner = owner
            }
            if layer == 24 && owner == "Window Server" && abs(x - f.origin.x) < 1 && abs(y - top) < 1 && abs(ww - f.width) < 1 && hh < 60 {
                menubar = true
            }
        }
        out.append("display \(screen.localizedName) \(Int(f.width))x\(Int(f.height)): S1 coveringWindow=\(s1) (\(s1owner)) S2 menubarPresent=\(menubar) -> fullscreenOther=\(s1 || !menubar)")
    }
    return out.joined(separator: "\n")
}
let secs = Double(CommandLine.arguments.dropFirst().first ?? "0") ?? 0
let t0 = Date()
var last = ""
repeat {
    let s = scan()
    if s != last { print(String(format: "[+%.1fs] ", Date().timeIntervalSince(t0)) + s); fflush(stdout); last = s }
    if secs > 0 { Thread.sleep(forTimeInterval: 0.25) }
} while Date().timeIntervalSince(t0) < secs
