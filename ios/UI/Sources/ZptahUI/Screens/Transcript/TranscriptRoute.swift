import SwiftUI

/// The pages of part 3.4 the pages a chat opens. Add the page to `TranscriptDestination`; nothing outside this folder changes.
public enum TranscriptRoute: Hashable, Sendable {
    case activity(ChatRef, item: String)
    case image(ChatRef, item: String)
    case document(ChatRef, item: String)
    case html(ChatRef, item: String)
    case diagram(ChatRef, item: String)

    var title: String {
        switch self {
        case .activity: "Activity"
        case .image: "Image"
        case .document: "Document"
        case .html: "Preview"
        case .diagram: "Diagram"
        }
    }
}

struct TranscriptDestination: View {
    let store: AppStore
    let route: TranscriptRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
