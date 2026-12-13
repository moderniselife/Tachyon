import SwiftUI
import WatchKit
import TachyonKit

@main
struct TachyonWatchApp: App {
    @State private var model = WatchModel()

    var body: some Scene {
        WindowGroup {
            WatchRoot().environment(model)
        }
    }
}

struct WatchRoot: View {
    @Environment(WatchModel.self) private var model

    var body: some View {
        if let client = model.client {
            WatchHome(client: client)
        } else {
            WatchSignIn()
        }
    }
}

// MARK: - Home

private struct WatchHome: View {
    @Environment(WatchModel.self) private var model
    let client: TachyonClient

    var body: some View {
        @Bindable var bindable = model
        NavigationStack {
            List {
                if model.hasSomethingPlaying {
                    Button { model.showNowPlaying = true } label: {
                        Label("Now Playing", systemImage: model.isPlaying ? "waveform" : "pause.circle")
                    }
                }
                WatchVideoSection(client: client)
                Section("Music") {
                    if let lib = model.musicLibrary {
                        Button {
                            Task { await model.playMusic(MusicQueueRequest(libraryId: lib.id, shuffle: true, limit: 200)) }
                        } label: {
                            Label("Shuffle all", systemImage: "shuffle")
                        }
                    }
                    NavigationLink { AlbumList(client: client) } label: {
                        Label("Recently added", systemImage: "square.stack")
                    }
                }
                Section("Audiobooks") {
                    NavigationLink { BookList(client: client) } label: {
                        Label("Audiobooks", systemImage: "headphones")
                    }
                }
                Section {
                    Button("Sign out", role: .destructive) { model.signOut() }
                } footer: {
                    Text(client.baseURL.host ?? "")
                }
            }
            .navigationTitle("Tachyon")
            .sheet(isPresented: $bindable.showNowPlaying) { NowPlayingView() }
            .alert("Tachyon", isPresented: Binding(get: { model.errorMessage != nil }, set: { if !$0 { model.errorMessage = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(model.errorMessage ?? "")
            }
        }
    }
}

// MARK: - Lists

private struct Cover: View {
    let client: TachyonClient
    let raw: String?

    var body: some View {
        AsyncImage(url: client.mediaURL(raw, width: 120)) { image in
            image.resizable().scaledToFill()
        } placeholder: {
            Color.gray.opacity(0.3)
        }
        .frame(width: 36, height: 36)
        .clipShape(RoundedRectangle(cornerRadius: 6))
    }
}

private struct AlbumList: View {
    @Environment(WatchModel.self) private var model
    let client: TachyonClient
    @State private var albums: [AlbumCard]?

    var body: some View {
        List {
            if let albums {
                if albums.isEmpty { Text("No music yet").foregroundStyle(.secondary) }
                ForEach(albums) { album in
                    Button {
                        Task { await model.playMusic(MusicQueueRequest(albumId: album.id)) }
                    } label: {
                        HStack {
                            Cover(client: client, raw: album.art.poster ?? album.art.thumb)
                            VStack(alignment: .leading) {
                                Text(album.title).lineLimit(2)
                                Text(album.artist).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                    }
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle("Recently added")
        .task { albums = (try? await client.albums(sort: "added", limit: 40).items) ?? [] }
    }
}

private struct BookList: View {
    @Environment(WatchModel.self) private var model
    let client: TachyonClient
    @State private var going: [BookCard]?
    @State private var added: [BookCard] = []

    var body: some View {
        List {
            if let going {
                if going.isEmpty && added.isEmpty { Text("No audiobooks yet").foregroundStyle(.secondary) }
                if !going.isEmpty {
                    Section("Continue") { ForEach(going) { row($0) } }
                }
                if !added.isEmpty {
                    Section("Recently added") { ForEach(added) { row($0) } }
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle("Audiobooks")
        .task {
            let g = ((try? await client.continueBooks()) ?? []).filter { $0.kind == .audiobook }
            added = ((try? await client.books(kind: .audiobook, sort: "added", limit: 30).items) ?? [])
                .filter { b in !g.contains { $0.id == b.id } }
            going = g
        }
    }

    private func row(_ b: BookCard) -> some View {
        Button {
            Task { await model.playBook(id: b.id) }
        } label: {
            HStack {
                Cover(client: client, raw: b.art.poster)
                VStack(alignment: .leading) {
                    Text(b.title).lineLimit(2)
                    if let a = b.author { Text(a).font(.footnote).foregroundStyle(.secondary).lineLimit(1) }
                }
            }
        }
    }
}

// MARK: - Sign in

private struct WatchSignIn: View {
    @Environment(WatchModel.self) private var model

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 10) {
                        Image(systemName: "iphone")
                            .font(.system(size: 30, weight: .light))
                            .foregroundStyle(Color(red: 0.54, green: 0.66, blue: 1))
                        Text("Open Tachyon on your iPhone")
                            .font(.headline)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    Text("Your watch signs in as your phone does, in a moment.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    NavigationLink { WatchSignInForm() } label: {
                        Text("Sign in on watch").frame(maxWidth: .infinity)
                    }
                    .tint(Color(red: 0.54, green: 0.66, blue: 1))
                    .padding(.top, 6)
                }
            }
            .navigationTitle("Tachyon")
        }
    }
}

private struct WatchSignInForm: View {
    @Environment(WatchModel.self) private var model
    @State private var server = ""
    @State private var username = ""
    @State private var password = ""

    var body: some View {
        Form {
            TextField("Server", text: $server)
                .textContentType(.URL)
            TextField("Username", text: $username)
                .textContentType(.username)
            SecureField("Password", text: $password)
            Button(model.busy ? "Signing in…" : "Sign in") {
                Task { await model.signIn(server: server, username: username, password: password) }
            }
            .disabled(model.busy || server.isEmpty || username.isEmpty)
            if let e = model.errorMessage {
                Text(e).font(.footnote).foregroundStyle(.red)
            }
        }
        .navigationTitle("Sign in")
    }
}
