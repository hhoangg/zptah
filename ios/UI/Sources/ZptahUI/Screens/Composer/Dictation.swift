import AVFoundation
import Speech
import SwiftUI

/// What is heard, above the recording bar.
struct DictationCard: View {
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Circle().fill(Tone.danger).frame(width: 8, height: 8)
                Text("Listening").type(.metaMedium, Tone.danger)
            }
            if !text.isEmpty { Text(text).type(.body).lineLimit(8).truncationMode(.head) }
            Text("Text goes in the message box. Nothing is sent until you tap Send.").type(.meta, Tone.muted)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
        .padding(.horizontal, Metric.margin)
    }
}

struct DictationBar: View {
    let state: DictationState
    let stop: () -> Void
    private static let bars = 24

    var body: some View {
        HStack(spacing: 12) {
            Circle().fill(Tone.danger).frame(width: 10, height: 10)
            Text(String(format: "%d:%02d", state.seconds / 60, state.seconds % 60)).type(.labelRegular).monospacedDigit()
            HStack(spacing: 4) {
                let levels = Array(state.levels.suffix(Self.bars))
                ForEach(0..<Self.bars, id: \.self) { index in
                    let heard = index < levels.count
                    Capsule()
                        .fill(heard ? Tone.text : Tone.faint)
                        .frame(width: 3, height: heard ? 4 + 24 * max(0, min(1, levels[index])) : [8, 18, 12, 22][index % 4])
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .clipped()
            .accessibilityHidden(true)
            Button(action: stop) {
                Icon(.stop, size: 20).foregroundStyle(Tone.inverse)
                    .frame(width: 36, height: 36)
                    .background(Tone.inverseSurface, in: Circle())
                    .frame(width: 48, height: 52)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .accessibilityLabel("Stop dictation")
        }
        .padding(.leading, 20)
        .padding(.trailing, 2)
        .frame(minHeight: 52)
        .glass(RoundedRectangle(cornerRadius: 26, style: .continuous), elevation: .bar)
        .padding(.horizontal, Metric.margin)
    }
}

/// Turns speech into text on the phone: nothing is sent to a speech service, and nothing is sent to the computer.
@MainActor
final class Dictation {
    private var engine: AVAudioEngine?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var clock: Task<Void, Never>?

    /// Listens into `chat.dictation` until `stop`. What cannot be done becomes a notice.
    func start(_ chat: ChatStore) async {
        guard engine == nil else { return }
        let speech = await Self.authorization()
        let microphone = await AVAudioApplication.requestRecordPermission()
        guard speech == .authorized, microphone else { return chat.note(.microphone) }
        guard let recognizer = SFSpeechRecognizer(), recognizer.isAvailable, recognizer.supportsOnDeviceRecognition else {
            return chat.note(ComposerNotice(kind: .dictation, title: "Dictation is not available", message: "This phone cannot recognise your language by itself."))
        }
        let engine = AVAudioEngine()
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.requiresOnDeviceRecognition = true
        request.shouldReportPartialResults = true
        do {
            try AVAudioSession.sharedInstance().setCategory(.record, mode: .measurement, options: .duckOthers)
            try AVAudioSession.sharedInstance().setActive(true, options: .notifyOthersOnDeactivation)
            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            guard format.sampleRate > 0 else { throw BackendError("No microphone") }
            Self.tap(input, format: format, into: request) { [weak chat] level in
                Task { @MainActor in
                    guard let levels = chat?.dictation?.levels else { return }
                    chat?.dictation?.levels = Array((levels + [level]).suffix(64))
                }
            }
            engine.prepare()
            try engine.start()
        } catch {
            engine.inputNode.removeTap(onBus: 0)
            return chat.note(ComposerNotice(kind: .dictation, title: "Dictation did not start", message: "The microphone is in use."))
        }
        self.engine = engine
        self.request = request
        chat.dictation = DictationState()
        task = Self.recognize(request, with: recognizer) { [weak chat] text in
            Task { @MainActor in chat?.dictation?.text = text }
        }
        clock = Task { [weak chat] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                if !Task.isCancelled { chat?.dictation?.seconds += 1 }
            }
        }
    }

    /// Stops listening and puts the words in the message box.
    func stop(_ chat: ChatStore) {
        clock?.cancel()
        if let engine {
            engine.inputNode.removeTap(onBus: 0)
            engine.stop()
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
        request?.endAudio()
        task?.cancel()
        engine = nil
        request = nil
        task = nil
        if let heard = chat.dictation?.text { chat.draft = DictationState.append(heard, to: chat.draft) }
        chat.dictation = nil
    }

    // These callbacks arrive on the system's own threads, so they are made outside the main actor.
    private nonisolated static func authorization() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { done in SFSpeechRecognizer.requestAuthorization { done.resume(returning: $0) } }
    }

    private nonisolated static func tap(_ input: AVAudioInputNode, format: AVAudioFormat, into request: SFSpeechAudioBufferRecognitionRequest, level: @escaping @Sendable (Double) -> Void) {
        input.installTap(onBus: 0, bufferSize: 2048, format: format) { buffer, _ in
            request.append(buffer)
            level(Self.level(buffer))
        }
    }

    private nonisolated static func recognize(_ request: SFSpeechAudioBufferRecognitionRequest, with recognizer: SFSpeechRecognizer, heard: @escaping @Sendable (String) -> Void) -> SFSpeechRecognitionTask {
        recognizer.recognitionTask(with: request) { result, _ in
            if let text = result?.bestTranscription.formattedString { heard(text) }
        }
    }

    /// The loudness of a buffer, 0 to 1.
    private nonisolated static func level(_ buffer: AVAudioPCMBuffer) -> Double {
        guard let samples = buffer.floatChannelData?[0], buffer.frameLength > 0 else { return 0 }
        var sum: Float = 0
        for index in 0..<Int(buffer.frameLength) { sum += samples[index] * samples[index] }
        return Double(min(1, (sum / Float(buffer.frameLength)).squareRoot() * 8))
    }
}
