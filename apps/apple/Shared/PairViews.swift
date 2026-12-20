import SwiftUI
import TachyonKit
import CoreImage.CIFilterBuiltins
#if os(iOS)
import AVFoundation
#endif

/// A QR code, drawn crisp (white quiet zone and all) so a phone camera reads it from across the room.
struct QRCodeView: View {
    let text: String

    var body: some View {
        if let image = Self.render(text) {
            Image(decorative: image, scale: 1)
                .interpolation(.none)
                .resizable()
                .scaledToFit()
                .padding(10)
                .background(Color.white, in: RoundedRectangle(cornerRadius: 12))
        }
    }

    static func render(_ text: String) -> CGImage? {
        let f = CIFilter.qrCodeGenerator()
        f.message = Data(text.utf8)
        f.correctionLevel = "M"
        guard let out = f.outputImage else { return nil }
        // whole-number scale so the squares stay sharp
        return CIContext().createCGImage(out.transformed(by: CGAffineTransform(scaleX: 8, y: 8)), from: out.transformed(by: CGAffineTransform(scaleX: 8, y: 8)).extent)
    }
}

/// "Sign in with your phone" on the sign-in screen. On Apple TV the code shows at once; elsewhere it opens on a tap.
/// A signed-in phone scans it (or types the code) and says yes; this device then gets a session of its own.
struct PairTVSection: View {
    @Environment(AppModel.self) private var app
    @State private var open = Metrics.isTV
    @State private var code: String?
    @State private var failed = false
    @State private var relayUrl: String?
    @State private var task: Task<Void, Never>?

    var body: some View {
        VStack(spacing: Metrics.pick(10, tv: 18)) {
            if !open {
                Button("Sign in with your phone") { open = true }
                    .buttonStyle(SecondaryButtonStyle())
            } else {
                Text("Or sign in with your phone")
                    .bodyText(Metrics.pick(15, tv: 24)).foregroundStyle(Palette.muted)
                if failed {
                    Text("Couldn't get a code from the server.")
                        .bodyText(Metrics.pick(14, tv: 22)).foregroundStyle(Palette.wait)
                    Button("Try again") { begin() }.buttonStyle(SecondaryButtonStyle())
                } else if let code, let server = app.client?.baseURL.absoluteString {
                    QRCodeView(text: PairLink.link(server: server, code: code))
                        .frame(width: Metrics.pick(180, tv: 260), height: Metrics.pick(180, tv: 260))
                        .accessibilityLabel("QR code to sign in with your phone")
                    Text(code)
                        .font(.system(size: Metrics.pick(32, tv: 56), weight: .semibold, design: .monospaced))
                        .tracking(6).foregroundStyle(Palette.text)
                        .accessibilityLabel("Code \(code.map(String.init).joined(separator: " "))")
                    Text("On your phone, open Tachyon, then Settings, Sign in a TV. Scan this or type the code there.")
                        .bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
                        .fixedSize(horizontal: false, vertical: true)
                        .multilineTextAlignment(.center)
                    if Metrics.isTV, let relayUrl {
                        // no Tachyon app on the phone: its camera opens the sign-in relay's page, where the email is typed
                        QRCodeView(text: relayTvLink(relayUrl: relayUrl, code: code))
                            .frame(width: 200, height: 200)
                            .accessibilityLabel("QR code to sign in with your email, for a phone without Tachyon")
                        Text("No Tachyon app on your phone? Scan this one, type your email, and open the link we send.")
                            .bodyText(22).foregroundStyle(Palette.muted)
                            .multilineTextAlignment(.center)
                    }
                } else {
                    ProgressView()
                }
                if !Metrics.isTV { Button("Cancel") { open = false }.buttonStyle(SecondaryButtonStyle()) }
            }
        }
        .onChange(of: open, initial: true) { _, now in now ? begin() : stop() }
        .onChange(of: code) { _, now in app.tvPairCode = now }
        .task { if Metrics.isTV { relayUrl = await app.client?.emailRelayUrl() } }
        .onDisappear { stop() }
    }

    private func stop() { task?.cancel(); task = nil; code = nil; app.tvPairCode = nil }

    private func begin() {
        task?.cancel()
        guard let client = app.client else { return }
        task = Task {
            while !Task.isCancelled {
                failed = false; code = nil
                do {
                    let start = try await client.pairStart(clientName: Metrics.isTV ? "Apple TV" : "iPhone")
                    code = start.code
                    let ends = Date().addingTimeInterval(TimeInterval(start.expiresIn - 5))
                    while !Task.isCancelled, Date() < ends {
                        try await Task.sleep(for: .seconds(2))
                        let r = try await client.pairPoll(code: start.code, secret: start.secret)
                        if r.status == "approved", let login = r.login { app.adoptPaired(login); return }
                    }
                    // the code ran out: make a new one
                } catch is CancellationError {
                    return
                } catch let e as ApiError where e.status == 404 {
                    continue
                } catch {
                    failed = true
                    return
                }
            }
        }
    }
}

/// The phone's side: scan a TV's code (or type it), say yes, and the TV signs itself in.
struct PairPhoneRows: View {
    @Environment(AppModel.self) private var app
    var initial: PairLink?
    @State private var text = ""
    @State private var asking: (code: String, device: String)?
    @State private var done: String?
    @State private var error: String?
    @State private var busy = false
    @State private var scanning = false

    var body: some View {
        Group {
            if let done {
                note("\(done) is signed in. You can sign it out any time from your devices.")
                Button("Sign in another TV") { self.done = nil }.buttonStyle(SecondaryButtonStyle())
            } else if let asking {
                Text("Sign in \(asking.device) as \(app.profile?.name ?? app.user?.name ?? "you")?")
                    .bodyText(Metrics.pick(16, tv: 26)).foregroundStyle(Palette.text)
                    .fixedSize(horizontal: false, vertical: true)
                Button { yes() } label: {
                    HStack { if busy { ProgressView().tint(Palette.bg) }; Text("Sign in") }.frame(maxWidth: .infinity)
                }
                .buttonStyle(PrimaryButtonStyle()).disabled(busy)
                Button("Cancel") { self.asking = nil }.buttonStyle(SecondaryButtonStyle())
            } else {
                #if os(iOS)
                let canScan = true
                #else
                let canScan = false
                #endif
                note("Open Tachyon on the TV and choose Sign in with your phone. Then type the code it shows here" + (canScan ? ", or scan it." : "."))
                Field(title: "Code from the TV", text: $text)
                    .onChange(of: text) { _, new in
                        let n = String(PairLink.normalise(new).prefix(6))
                        if n != new { text = n }
                    }
                Button("Next") { look(PairLink.parse(text)) }
                    .buttonStyle(PrimaryButtonStyle()).disabled(busy || text.count < 6)
                #if os(iOS)
                Button("Scan the code") { scanning = true }.buttonStyle(SecondaryButtonStyle())
                #endif
            }
            if let error {
                Text(error).bodyText(Metrics.pick(13, tv: 20), style: .footnote).foregroundStyle(Palette.wait)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        #if os(iOS)
        .sheet(isPresented: $scanning) {
            QRScannerView { scanned in
                scanning = false
                guard let link = PairLink.parse(scanned) else {
                    error = "That is not a code from a Tachyon TV."
                    return
                }
                look(link)
            } onCancel: { scanning = false }
        }
        #endif
        .task { if let initial { look(initial) } }
    }

    private func note(_ s: String) -> some View {
        Text(s).bodyText(Metrics.pick(13, tv: 22)).foregroundStyle(Palette.muted)
            .fixedSize(horizontal: false, vertical: true)
    }

    private func look(_ link: PairLink?) {
        error = nil
        guard let link else { error = "That is not a code from a Tachyon TV. It is six letters and numbers."; return }
        guard link.isFor(app.client?.baseURL.absoluteString) else {
            error = "That TV is waiting on a different server. Switch to that server on this device and try again."
            return
        }
        guard let client = app.client else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                let info = try await client.pairInfo(code: link.code)
                asking = (link.code, info.device)
            } catch let e as ApiError where e.status == 429 {
                error = "Too many wrong codes. Wait a few minutes and try again."
            } catch let e as ApiError where e.status == 404 {
                error = "That code is wrong or has run out. Check the TV, which shows a new one every ten minutes."
            } catch {
                self.error = error.localizedDescription
            }
        }
    }

    private func yes() {
        guard let asking, let client = app.client else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                let r = try await client.pairApprove(code: asking.code)
                done = r.device.isEmpty ? "The TV" : r.device
                self.asking = nil
                text = ""
            } catch {
                self.error = "Couldn't sign the TV in. The code may have run out; check the TV and try again."
                self.asking = nil
            }
        }
    }
}

/// A TV code that came in a link (the phone's camera read the QR code): ask, then sign the TV in.
struct PairLinkSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let link: PairLink

    var body: some View {
        OnboardingFrame(heading: "Sign in a TV", subheading: app.phase == .ready ? "A TV is waiting for you to say yes." : "Sign in to Tachyon on this device first, then scan the TV's code again.") {
            if app.phase == .ready { PairPhoneRows(initial: link) }
            Button("Close") { dismiss() }.buttonStyle(SecondaryButtonStyle())
        }
    }
}

#if os(iOS)
/// The camera, looking for a QR code. No camera permission is asked until this screen opens.
struct QRScannerView: UIViewControllerRepresentable {
    let onCode: (String) -> Void
    let onCancel: () -> Void

    func makeUIViewController(context: Context) -> ScannerController {
        let c = ScannerController()
        c.onCode = onCode
        c.onCancel = onCancel
        return c
    }

    func updateUIViewController(_ vc: ScannerController, context: Context) {}

    final class ScannerController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
        var onCode: ((String) -> Void)?
        var onCancel: (() -> Void)?
        private let session = AVCaptureSession()
        private var found = false

        override func viewDidLoad() {
            super.viewDidLoad()
            view.backgroundColor = .black
            let close = UIButton(type: .system)
            close.setTitle("Cancel", for: .normal)
            close.tintColor = .white
            close.translatesAutoresizingMaskIntoConstraints = false
            close.addTarget(self, action: #selector(cancel), for: .touchUpInside)
            view.addSubview(close)
            NSLayoutConstraint.activate([
                close.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
                close.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -16),
            ])
            AVCaptureDevice.requestAccess(for: .video) { ok in
                DispatchQueue.main.async { if ok { self.start() } else { self.denied() } }
            }
        }

        @objc private func cancel() { onCancel?() }

        private func denied() {
            let l = UILabel()
            l.text = "Tachyon needs the camera to scan the code. Allow it in Settings, or type the code instead."
            l.textColor = .white
            l.numberOfLines = 0
            l.textAlignment = .center
            l.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(l)
            NSLayoutConstraint.activate([
                l.centerYAnchor.constraint(equalTo: view.centerYAnchor),
                l.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: 24),
                l.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -24),
            ])
        }

        private func start() {
            guard let device = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: device),
                  session.canAddInput(input) else { return denied() }
            session.addInput(input)
            let output = AVCaptureMetadataOutput()
            guard session.canAddOutput(output) else { return denied() }
            session.addOutput(output)
            output.setMetadataObjectsDelegate(self, queue: .main)
            output.metadataObjectTypes = [.qr]
            let layer = AVCaptureVideoPreviewLayer(session: session)
            layer.frame = view.bounds
            layer.videoGravity = .resizeAspectFill
            view.layer.insertSublayer(layer, at: 0)
            DispatchQueue.global(qos: .userInitiated).async { self.session.startRunning() }
        }

        override func viewDidLayoutSubviews() {
            super.viewDidLayoutSubviews()
            view.layer.sublayers?.first { $0 is AVCaptureVideoPreviewLayer }?.frame = view.bounds
        }

        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            if session.isRunning { session.stopRunning() }
        }

        func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
            guard !found, let text = (objects.first as? AVMetadataMachineReadableCodeObject)?.stringValue else { return }
            found = true
            onCode?(text)
        }
    }
}
#endif
