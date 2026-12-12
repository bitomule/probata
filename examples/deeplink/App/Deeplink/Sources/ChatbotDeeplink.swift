import Foundation

/// Reads a `<scheme>://chatbot` link into the values the chatbot opens with.
struct ChatbotDeeplink: Equatable {
    let source: String
    let sourceInfo: String?
    let message: String?

    init?(url: URL) {
        guard url.host == "chatbot",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
              let source = items.first(where: { $0.name == "source" })?.value
        else { return nil }
        // Keys the link does not declare are dropped.
        self.source = source
        self.sourceInfo = items.first(where: { $0.name == "sourceInfo" })?.value
        self.message = items.first(where: { $0.name == "message" })?.value
    }
}
