import AVFoundation
import SwiftUI
import ZptahUI

/// S16 and S17, once after signing in.
struct FirstRunFlow: View {
    @EnvironmentObject private var model: AppModel
    @State private var asks = true
    @State private var finished = true
    @State private var stay = false

    var body: some View {
        if stay {
            StayConnectedScreen(allow: { model.setKeepAlive(true); done() }, skip: done)
        } else {
            // The computer raises no alert of its own for a Mono's message, so there is no switch for one.
            NotificationsStepScreen(asks: $asks, finished: $finished, monos: nil, turnOn: {
                model.prefs.notifyAsks = asks
                model.prefs.notifyFinished = finished
                Task {
                    _ = await model.notifications.requestPermission()
                    next()
                }
            }, skip: next)
        }
    }

    private func next() {
        if model.prefs.keepAlive { done() } else { stay = true }
    }

    private func done() {
        model.objectWillChange.send()
        model.prefs.onboarded = true
    }
}

/// S23 and S139 to S144 on the real link: why the computer does not let this phone in.
struct LinkBlockedView: View {
    @EnvironmentObject private var model: AppModel
    let desktop: Desktop

    var body: some View {
        switch model.linkStatus {
        case .pending:
            // No route takes a request back without a passkey check, so this only leaves the screen. The whole
            // fingerprint is shown, as the web app does.
            WaitingScreen(computer: desktop.name, fingerprint: model.deviceFingerprint ?? "", back: leave, actionLabel: "Switch computer", action: leave)
        case .stopped(let reason, _):
            switch reason {
            case "key_changed": KeyChangedFlow(desktop: desktop)
            case "revoked", "403", "4003": AccessRevokedScreen(computer: desktop.name, askAgain: { Task { await model.askAgain(desktop) } }, switchComputer: leave)
            case "phone_unknown": AccessRevokedScreen(computer: desktop.name, forgotten: true, askAgain: { Task { await model.askAgain(desktop) } }, switchComputer: leave)
            case "404": ComputerGoneScreen(computer: desktop.name, pair: nil, computers: leave)
            default: RefusedScreen(computer: desktop.name, reasons: [refusal(reason)], retry: { model.switchTo(desktop) }, switchComputer: leave)
            }
        default:
            Color.clear
        }
    }

    private func refusal(_ reason: String) -> RefusedScreen.Reason {
        switch reason {
        case "connect": .requestFailed
        case "bye": .notAccepted
        case "4011": .accountBlocked
        case "bad_directory": .badKey
        default: .closed
        }
    }

    private func leave() { model.switchTo(nil) }
}

/// S139, then the computer's check code, then S140 and S141. The pin changes only in `AppModel.trustKey`.
private struct KeyChangedFlow: View {
    @EnvironmentObject private var model: AppModel
    let desktop: Desktop
    @State private var scanning = false
    @State private var link = ""
    @State private var outcome: VerifyOutcome?
    @State private var busy = false

    var body: some View {
        if let outcome {
            if case .confirm(let fingerprint) = outcome {
                VerifyKeyScreen(computer: desktop.name, fingerprint: fingerprint, back: reset,
                                trust: { run { await model.trustKey(fingerprint: fingerprint) } }, reject: reset)
            } else {
                VerifyResultScreen(computer: desktop.name, results: [result(outcome)], back: reset,
                                   actionLabel: outcome == .verified ? "Open \(desktop.name)" : "Go back",
                                   action: outcome == .verified ? { model.switchTo(desktop) } : reset)
            }
        } else if scanning {
            CheckCodeView(computer: desktop.name, link: $link, back: { scanning = false }) { text in
                run { await model.verifyKey(link: text) }
            }
        } else {
            // The full fingerprints differ somewhere; three groups are what a row holds.
            KeyChangedScreen(computer: desktop.name, trusted: String((model.changedKey?.pinned ?? "").prefix(12)),
                             now: String((model.changedKey?.now ?? "").prefix(12)), scan: { scanning = true }, switchComputer: { model.switchTo(nil) })
        }
    }

    private func reset() {
        outcome = nil
        scanning = false
        link = ""
    }

    private func run(_ check: @escaping () async -> VerifyOutcome) {
        guard !busy else { return }
        busy = true
        Task {
            outcome = await check()
            busy = false
        }
    }

    private func result(_ outcome: VerifyOutcome) -> VerifyResultScreen.Result {
        switch outcome {
        case .verified: .verified
        case .mismatch: .mismatch
        case .incomplete, .confirm: .incomplete
        case .notFound: .notFound
        case .unreachable: .unreachable
        }
    }
}

/// The camera on the computer's check code, or a box for its link where there is no camera to use.
private struct CheckCodeView: View {
    let computer: String
    @Binding var link: String
    let back: () -> Void
    let done: (String) -> Void
    @State private var access = AVCaptureDevice.authorizationStatus(for: .video)
    private let hasCamera = AVCaptureDevice.default(for: .video) != nil

    var body: some View {
        Group {
            if hasCamera, access == .authorized {
                ScanScreen(title: "Verify \(computer)",
                           message: "On \(computer) open Settings, Devices, Web app and choose Verify on another device. Point the camera at the code.",
                           fieldLabel: "Or paste that link", foot: "The code carries the computer's full fingerprint.",
                           code: $link, back: back, done: { done(link) }) {
                    CodeCamera { text in done(text) }
                }
            } else {
                CameraOffScreen(title: "Verify \(computer)", fieldLabel: "Check link", code: $link, back: back,
                                openSettings: hasCamera && access == .denied ? { if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) } } : nil,
                                done: { done(link) })
            }
        }
        .task {
            if hasCamera, access == .notDetermined {
                _ = await AVCaptureDevice.requestAccess(for: .video)
                access = AVCaptureDevice.authorizationStatus(for: .video)
            }
        }
    }
}

/// Reads QR codes; reports the first one.
private struct CodeCamera: UIViewRepresentable {
    let found: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(found: found) }

    func makeUIView(context: Context) -> Preview {
        let view = Preview()
        let session = context.coordinator.session
        guard let device = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input) else { return view }
        session.addInput(input)
        let output = AVCaptureMetadataOutput()
        guard session.canAddOutput(output) else { return view }
        session.addOutput(output)
        output.setMetadataObjectsDelegate(context.coordinator, queue: .main)
        if output.availableMetadataObjectTypes.contains(.qr) { output.metadataObjectTypes = [.qr] }
        view.layer.session = session
        view.layer.videoGravity = .resizeAspectFill
        context.coordinator.queue.async { session.startRunning() }
        return view
    }

    func updateUIView(_ view: Preview, context: Context) {}

    static func dismantleUIView(_ view: Preview, coordinator: Coordinator) {
        let session = coordinator.session
        coordinator.queue.async { session.stopRunning() }
    }

    final class Preview: UIView {
        override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
        override var layer: AVCaptureVideoPreviewLayer { super.layer as! AVCaptureVideoPreviewLayer }
    }

    final class Coordinator: NSObject, AVCaptureMetadataOutputObjectsDelegate {
        let session = AVCaptureSession()
        let queue = DispatchQueue(label: "app.zptah.code-camera")
        private let found: (String) -> Void
        private var reported = false

        init(found: @escaping (String) -> Void) { self.found = found }

        func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
            guard !reported, let text = (objects.first as? AVMetadataMachineReadableCodeObject)?.stringValue else { return }
            reported = true
            found(text)
        }
    }
}
