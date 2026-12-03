// Fake "another app's full screen": a borderless layer-0 window covering the main display for N seconds.
import Cocoa
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let f = NSScreen.screens[0].frame
let w = NSWindow(contentRect: f, styleMask: [.borderless], backing: .buffered, defer: false)
w.backgroundColor = .black
w.level = .normal
w.ignoresMouseEvents = true
w.orderFrontRegardless()
let secs = Double(CommandLine.arguments.dropFirst().first ?? "6") ?? 6
DispatchQueue.main.asyncAfter(deadline: .now() + secs) { NSApp.terminate(nil) }
app.run()
