import SwiftUI

/// A new Zeist account chooses its username before anything else, as in the main Zeist app: 3 to 20 letters and numbers,
/// checked as it is typed. Shown over everything by Root while the account has none (Account.asksForHandle).
struct UsernameScreen: View {
    @State private var account = Account.shared
    @State private var text = ""
    @State private var note = "3 to 20 letters and numbers."
    @State private var free = false
    @State private var saving = false
    @State private var check: Task<Void, Never>?
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Choose a username").font(Z.title(34)).padding(.bottom, 10)
            Text("It's what other players see, along with your mark. Your name and email stay private.")
                .font(Z.text(16)).foregroundStyle(Z.soft).padding(.bottom, 28)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 0) {
                Text("\(Hosts.short)/").foregroundStyle(Z.dim)
                TextField("", text: $text)
                    .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.asciiCapable)
                    .focused($focused).submitLabel(.continue).onSubmit(save)
                    .accessibilityLabel("Username")
                    .accessibilityIdentifier("username-field")
            }
            .font(Z.text(20))
            .padding(.horizontal, 18).frame(height: 58)
            .background(RoundedRectangle(cornerRadius: 16).fill(Z.faint))
            .overlay(RoundedRectangle(cornerRadius: 16).stroke(focused ? Z.soft : Z.hair, lineWidth: 1))
            Text(note).font(Z.text(14)).foregroundStyle(free ? Color(red: 0.56, green: 0.81, blue: 0.62) : Z.soft)
                .padding(.top, 10).animation(nil, value: note)
                .accessibilityIdentifier("username-note")
            Spacer()
            Button(action: save) {
                Text("Continue").font(Z.medium(17)).foregroundStyle(Z.ground).frame(maxWidth: .infinity).frame(height: 54)
                    .background(Capsule().fill(Z.ink.opacity(free ? 1 : 0.35)))
            }
            .buttonStyle(.plain).disabled(!free || saving)
            .accessibilityIdentifier("username-continue")
            Text("You can change it once a month.").font(Z.text(13)).foregroundStyle(Z.dim).padding(.top, 12)
            // A way out for an account that has no username yet, as on the web's welcome page.
            Button { Task { await account.signOut() } } label: {
                Text("Sign out").font(Z.text(13)).foregroundStyle(Z.dim).underline().padding(.vertical, 12).contentShape(Rectangle())
            }
            .buttonStyle(.plain).padding(.top, 10).accessibilityIdentifier("username-sign-out")
        }
        .padding(26)
        .foregroundStyle(Z.ink)
        .background(Z.ground.ignoresSafeArea())
        .onAppear { focused = true }
        .onChange(of: text) { _, v in
            let clean = String(v.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }.prefix(20))
            if clean != v { text = clean; return }
            free = false
            check?.cancel()
            guard clean.count >= 3 else { note = "3 to 20 letters and numbers."; return }
            check = Task {
                try? await Task.sleep(for: .milliseconds(250))
                guard !Task.isCancelled else { return }
                let problem = await account.handleProblem(clean)
                guard !Task.isCancelled, clean == text else { return }
                free = problem == nil
                note = problem ?? "\(clean) is free."
            }
        }
    }

    private func save() {
        guard free, !saving else { return }
        saving = true
        Task {
            if let problem = await account.claim(text) { note = problem; free = false; Feel.shared.refuse() }
            saving = false
        }
    }
}
