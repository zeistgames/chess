import SafariServices
import SwiftUI

struct VisitQuestion: View {
    let openPrivacy: () -> Void

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 6) {
                question.fixedSize()
                buttons
            }
            VStack(alignment: .leading, spacing: 0) {
                question
                buttons
            }
        }
        .padding(.horizontal, 6)
        .padding(.vertical, 2)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Z.raised, in: RoundedRectangle(cornerRadius: 10))
        .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(Z.hair) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("visit-question")
    }

    private var question: some View {
        Text("Can we see which games you come back for?")
            .font(Z.text(13))
            .fixedSize(horizontal: false, vertical: true)
    }

    private var buttons: some View {
        HStack(spacing: 4) {
            Button(action: openPrivacy) {
                pill("Privacy")
            }
            option("No", yes: false)
            option("Yes", yes: true)
        }
        .buttonStyle(.plain)
    }

    private func pill(_ text: String) -> some View {
        Text(text).font(Z.medium(12))
            .padding(.horizontal, 6)
            .frame(minWidth: 44, minHeight: 26)
            .background { Capsule().strokeBorder(Z.hair) }
            .frame(minHeight: 44)
            .contentShape(Rectangle())
    }

    private func option(_ title: String, yes: Bool) -> some View {
        Button { Measure.shared.answer(yes) } label: {
            pill(title)
        }
        .accessibilityIdentifier(yes ? "consent-yes" : "consent-no")
    }
}

struct VisitPrivacyPage: UIViewControllerRepresentable {
    let done: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(onClose: done) }

    func makeUIViewController(context: Context) -> SFSafariViewController {
        let browser = SFSafariViewController(url: Hosts.page("privacy"))
        browser.delegate = context.coordinator
        return browser
    }

    func updateUIViewController(_ browser: SFSafariViewController, context: Context) {
        context.coordinator.onClose = done
    }

    final class Coordinator: NSObject, SFSafariViewControllerDelegate {
        var onClose: () -> Void

        init(onClose: @escaping () -> Void) { self.onClose = onClose }

        func safariViewControllerDidFinish(_ controller: SFSafariViewController) { onClose() }
    }
}
