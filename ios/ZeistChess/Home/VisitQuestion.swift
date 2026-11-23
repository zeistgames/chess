import SwiftUI

struct VisitQuestion: View {
    @Environment(\.openURL) private var openURL

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("Can we see which games you come back for?")
                .font(Z.text(15))
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Button {
                    Measure.shared.dismissQuestion()
                    openURL(Hosts.page("privacy"))
                } label: {
                    Text("Privacy").font(Z.medium(13)).underline()
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                option("No", yes: false)
                option("Yes", yes: true)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Z.raised, in: RoundedRectangle(cornerRadius: 14))
        .overlay { RoundedRectangle(cornerRadius: 14).strokeBorder(Z.hair) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("visit-question")
    }

    private func option(_ title: String, yes: Bool) -> some View {
        Button { Measure.shared.answer(yes) } label: {
            Text(title).font(Z.medium(13))
                .frame(width: 48, height: 32)
                .background { Capsule().strokeBorder(Z.hair) }
                .frame(height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityIdentifier(yes ? "consent-yes" : "consent-no")
    }
}
