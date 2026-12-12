import Foundation
import Nimble
import Quick
@testable import Deeplink

final class ChatbotDeeplinkTests: QuickSpec {
    override class func spec() {
        describe("ChatbotDeeplink") {
            // spec: chatbot-deeplink/opens-the-chatbot-with-source-sourceinfo-and-message
            it("opens with the source, sourceInfo and message of the link") {
                let url = URL(string: "myapp://chatbot?source=help_center&sourceInfo=360001&message=Hello%20World")!
                let deeplink = ChatbotDeeplink(url: url)
                expect(deeplink?.source).to(equal("help_center"))
                expect(deeplink?.sourceInfo).to(equal("360001"))
                expect(deeplink?.message).to(equal("Hello World"))
            }

            // spec: chatbot-deeplink/ignores-unknown-keys
            it("opens all the same when the link carries keys it does not declare") {
                let url = URL(string: "myapp://chatbot?utm_source=mail&source=help_center&campaign=spring&message=Hello")!
                let deeplink = ChatbotDeeplink(url: url)
                let opens = deeplink != nil
                expect(opens).to(beTrue())
                expect(deeplink?.source).to(equal("help_center"))
                expect(deeplink?.message).to(equal("Hello"))
            }
        }
    }
}
