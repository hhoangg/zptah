// Lists on-screen windows (owner, number, layer, bounds, alpha, sharing state) as JSON lines.
// CGWindowListCopyWindowInfo needs no permission for these fields (names do).
import Cocoa
let opts: CGWindowListOption = [.optionOnScreenOnly]
guard let list = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) as? [[String: Any]] else { exit(1) }
for w in list {
    let b = w[kCGWindowBounds as String] as? [String: Any] ?? [:]
    let owner = (w[kCGWindowOwnerName as String] as? String ?? "").replacingOccurrences(of: "\"", with: "")
    print("{\"num\":\(w[kCGWindowNumber as String] ?? 0),\"owner\":\"\(owner)\",\"pid\":\(w[kCGWindowOwnerPID as String] ?? 0),\"layer\":\(w[kCGWindowLayer as String] ?? 0),\"alpha\":\(w[kCGWindowAlpha as String] ?? 0),\"sharing\":\(w[kCGWindowSharingState as String] ?? -1),\"x\":\(b["X"] ?? 0),\"y\":\(b["Y"] ?? 0),\"w\":\(b["Width"] ?? 0),\"h\":\(b["Height"] ?? 0)}")
}
