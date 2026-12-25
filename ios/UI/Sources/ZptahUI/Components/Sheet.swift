import SwiftUI

/// The chrome of a sheet: title and a word on the right. Present it with `bottomSheet`.
struct SheetScaffold<Content: View>: View {
    let title: String
    /// The word on the right; `nil` for none.
    var done: String? = "Done"
    var canDone = true
    /// The word on the left, if the sheet has one ("Cancel", "Clear").
    var cancel: (title: String, run: () -> Void)?
    let onDone: () -> Void
    @ViewBuilder let content: Content
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(spacing: 0) {
            // At the largest sizes the two words leave no room between them: the title goes under them.
            let header = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 6)) : AnyLayout(ZStackLayout())
            header {
                if !typeSize.isAccessibilitySize { heading.lineLimit(1).padding(.horizontal, 56) }
                HStack {
                    if let cancel {
                        Button(action: cancel.run) { Text(cancel.title).type(.row, Tone.muted).touchTarget(height: 21) }.buttonStyle(PressableStyle())
                    }
                    Spacer()
                    if let done {
                        Button(action: onDone) { Text(done).type(.button, Tone.accent).touchTarget(height: 20) }.buttonStyle(PressableStyle())
                            .disabled(!canDone).opacity(canDone ? 1 : 0.4)
                    }
                }
                if typeSize.isAccessibilitySize { heading.lineLimit(2).multilineTextAlignment(.center) }
            }
            .padding(.horizontal, Metric.margin)
            .frame(minHeight: 52)
            ScrollView {
                content.padding(.horizontal, Metric.margin).padding(.top, 8).padding(.bottom, 24)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
    }

    private var heading: some View { Text(title).type(.headline).accessibilityAddTraits(.isHeader) }
}

extension View {
    /// The sheet of the design: the full width of the screen, rounded at the top, as tall as `height` (less on a small
    /// screen, where its content scrolls). The system's own sheet floats inset at this size on iOS 26 and later.
    func bottomSheet<Item: Identifiable & Equatable, Sheet: View>(item: Binding<Item?>, height: @escaping (Item) -> CGFloat, @ViewBuilder content: @escaping (Item) -> Sheet) -> some View {
        fullScreenCover(item: item) { value in
            BottomSheetHost(height: height(value), close: { item.wrappedValue = nil }) { content(value) }
        }
        // The cover itself does not slide; the panel inside it does.
        .transaction(value: item.wrappedValue) { $0.disablesAnimations = true }
    }

    func bottomSheet<Sheet: View>(isPresented: Binding<Bool>, height: CGFloat, @ViewBuilder content: @escaping () -> Sheet) -> some View {
        fullScreenCover(isPresented: isPresented) {
            BottomSheetHost(height: height, close: { isPresented.wrappedValue = false }, content: content)
        }
        .transaction(value: isPresented.wrappedValue) { $0.disablesAnimations = true }
    }
}

private struct BottomSheetHost<Content: View>: View {
    let height: CGFloat
    let close: () -> Void
    @ViewBuilder let content: Content
    @State private var shown = false
    @State private var drag: CGFloat = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        GeometryReader { space in
            ZStack(alignment: .bottom) {
                Tone.scrim
                    .opacity(shown ? 1 : 0)
                    .ignoresSafeArea()
                    .onTapGesture(perform: close)
                    .accessibilityHidden(true)
                if shown {
                    VStack(spacing: 0) {
                        Capsule().fill(Tone.faint).frame(width: 36, height: 5)
                            .padding(.top, 9)
                            .frame(maxWidth: .infinity, minHeight: 18, maxHeight: 18, alignment: .top)
                            .contentShape(Rectangle().inset(by: -8))
                            .gesture(DragGesture().onChanged { drag = max(0, $0.translation.height) }.onEnded { value in
                                if value.translation.height > 80 || value.predictedEndTranslation.height > 200 { close() } else { withAnimation { drag = 0 } }
                            })
                            .accessibilityElement()
                            .accessibilityLabel("Close the sheet")
                            .accessibilityAddTraits(.isButton)
                            .accessibilityAction(.default, close)
                        content
                    }
                    // The height counts from the screen edge, so the home indicator area is part of it.
                    .frame(height: max(160, min(typeSize.isAccessibilitySize ? space.size.height : height - space.safeAreaInsets.bottom, space.size.height - 8)))
                    .frame(maxWidth: 640)
                    .frame(maxWidth: .infinity)
                    .background(alignment: .top) {
                        UnevenRoundedRectangle(topLeadingRadius: Metric.sheetRadius, topTrailingRadius: Metric.sheetRadius, style: .continuous)
                            .fill(Tone.sheet)
                            .ignoresSafeArea(edges: .bottom)
                    }
                    .offset(y: drag)
                    .transition(reduceMotion ? .opacity : .move(edge: .bottom))
                    .accessibilityAddTraits(.isModal)
                    .accessibilityAction(.escape, close)
                }
            }
        }
        .presentationBackground(.clear)
        .preferredColorScheme(.dark)
        .tint(Tone.accent)
        .onAppear { withAnimation(.easeOut(duration: 0.25)) { shown = true } }
    }
}

/// A sheet that asks before something happens: a round mark, a title, a few lines, and the two answers.
struct ConfirmSheet<Extra: View, Buttons: View>: View {
    let icon: IconName
    let color: Color
    let fill: Color
    /// The space above the mark, under the handle.
    var top: CGFloat = 18
    let title: String
    let message: String
    var messageAlignment = TextAlignment.center
    @ViewBuilder let extra: Extra
    @ViewBuilder let buttons: Buttons

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                Icon(icon, size: 28)
                    .foregroundStyle(color)
                    .frame(width: 64, height: 64)
                    .background(fill, in: Circle())
                    .padding(.top, top)
                Text(title).type(.title).multilineTextAlignment(.center).padding(.top, 16).accessibilityAddTraits(.isHeader)
                Text(message).type(.body, Tone.soft).multilineTextAlignment(messageAlignment)
                    .frame(maxWidth: .infinity, alignment: messageAlignment == .leading ? .leading : .center).padding(.top, 10)
                extra
                VStack(spacing: 10) { buttons }.padding(.top, 22)
            }
            .padding(.horizontal, Metric.margin)
            .padding(.bottom, 8)
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

/// The switch of the design.
struct PillToggleStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 12) {
                configuration.label.frame(maxWidth: .infinity, alignment: .leading)
                Capsule()
                    .fill(configuration.isOn ? Tone.accent : Tone.rail)
                    .frame(width: 51, height: 31)
                    .overlay(alignment: configuration.isOn ? .trailing : .leading) {
                        Circle().fill(.white).frame(width: 27, height: 27).padding(2)
                    }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
    }
}
