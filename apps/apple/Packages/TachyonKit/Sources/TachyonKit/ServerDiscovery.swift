import Foundation
import Network

/// A Tachyon server found on the home network.
public struct FoundServer: Hashable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let url: String
    public init(id: String, name: String, url: String) {
        self.id = id
        self.name = name
        self.url = url
    }
}

/// Finding the server without typing its address: Bonjour (`_tachyon._tcp`, TXT `id`, `name`, `v`) and a
/// UDP probe to port 7391 for networks that block mDNS. Both run together; a server seen both ways
/// is listed once (by its id).
public enum ServerDiscovery {
    public static let serviceType = "_tachyon._tcp"
    public static let probePort: UInt16 = 7391
    public static let probe = "who is TachyonServer?"

    private struct Reply: Decodable {
        let id: String?
        let name: String?
        let port: Int?
    }

    /// A server's base URL; IPv6 literals get their brackets (and lose the interface zone).
    public static func url(host: String, port: Int) -> String {
        let h = host.split(separator: "%", maxSplits: 1).first.map(String.init) ?? host
        return h.contains(":") ? "http://[\(h)]:\(port)" : "http://\(h):\(port)"
    }

    /// The server behind a UDP answer that came from `host`, or nil when it isn't a Tachyon answer.
    public static func parseProbeReply(_ data: Data, host: String) -> FoundServer? {
        guard let r = try? JSONDecoder().decode(Reply.self, from: data),
              let id = r.id, !id.isEmpty, let port = r.port, (1...65535).contains(port) else { return nil }
        let name = (r.name ?? "").trimmingCharacters(in: .whitespaces)
        return FoundServer(id: id, name: name.isEmpty ? "Tachyon" : name, url: url(host: host, port: port))
    }

    /// The server behind a Bonjour answer: its TXT records and the address and port it resolved to.
    public static func fromTxt(_ txt: [String: String], host: String, port: Int) -> FoundServer? {
        guard let id = txt["id"], !id.isEmpty, (1...65535).contains(port) else { return nil }
        let name = (txt["name"] ?? "").trimmingCharacters(in: .whitespaces)
        return FoundServer(id: id, name: name.isEmpty ? "Tachyon" : name, url: url(host: host, port: port))
    }

    /// Both ways at once; ends after `seconds`. Each server is emitted once.
    public static func find(seconds: Int = 6) -> AsyncStream<FoundServer> {
        AsyncStream { continuation in
            let seen = Seen()
            let emit: @Sendable (FoundServer) -> Void = { s in
                if seen.add(s.id) { continuation.yield(s) }
            }
            let browser = Browser(emit: emit)
            browser.start()
            let udp = Task.detached { await probeUDP(seconds: seconds, emit: emit) }
            let end = Task {
                try? await Task.sleep(nanoseconds: UInt64(seconds) * 1_000_000_000)
                continuation.finish()
            }
            continuation.onTermination = { _ in
                browser.stop()
                udp.cancel()
                end.cancel()
            }
        }
    }

    private final class Seen: @unchecked Sendable {
        private let lock = NSLock()
        private var ids = Set<String>()
        func add(_ id: String) -> Bool {
            lock.lock(); defer { lock.unlock() }
            return ids.insert(id).inserted
        }
    }

    // MARK: Bonjour

    private final class Browser: @unchecked Sendable {
        private let emit: @Sendable (FoundServer) -> Void
        private var browser: NWBrowser?
        private var connections: [NWConnection] = []
        private let queue = DispatchQueue(label: "tachyon.discovery")

        init(emit: @escaping @Sendable (FoundServer) -> Void) { self.emit = emit }

        func start() {
            let b = NWBrowser(for: .bonjourWithTXTRecord(type: ServerDiscovery.serviceType, domain: nil), using: NWParameters())
            b.browseResultsChangedHandler = { [weak self] results, _ in
                for r in results { self?.resolve(r) }
            }
            b.start(queue: queue)
            browser = b
        }

        func stop() {
            browser?.cancel()
            queue.async { [connections] in connections.forEach { $0.cancel() } }
        }

        /// Opens a connection to the advertised service only to learn the address and port it resolves to.
        private func resolve(_ result: NWBrowser.Result) {
            guard case .bonjour(let record) = result.metadata else { return }
            var txt: [String: String] = [:]
            for key in ["id", "name", "v"] {
                if case .string(let value)? = record.getEntry(for: key) { txt[key] = value }
            }
            guard txt["id"] != nil else { return }
            let params = NWParameters.tcp
            if let ip = params.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options { ip.version = .v4 }
            let c = NWConnection(to: result.endpoint, using: params)
            connections.append(c)
            c.stateUpdateHandler = { [weak c, emit] state in
                guard let c else { return }
                if case .ready = state {
                    if case .hostPort(let host, let port)? = c.currentPath?.remoteEndpoint {
                        let h = "\(host)".split(separator: "%").first.map(String.init) ?? "\(host)"
                        if let s = ServerDiscovery.fromTxt(txt, host: h, port: Int(port.rawValue)) { emit(s) }
                    }
                    c.cancel()
                } else if case .failed = state {
                    c.cancel()
                }
            }
            c.start(queue: queue)
        }
    }

    // MARK: UDP probe

    private static func broadcastAddresses() -> [in_addr] {
        var list: [in_addr] = [in_addr(s_addr: INADDR_BROADCAST.bigEndian)]
        var ifap: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&ifap) == 0, let first = ifap else { return list }
        defer { freeifaddrs(first) }
        var p: UnsafeMutablePointer<ifaddrs>? = first
        while let cur = p {
            let flags = Int32(cur.pointee.ifa_flags)
            if flags & IFF_BROADCAST != 0, flags & IFF_UP != 0, let dst = cur.pointee.ifa_dstaddr,
               dst.pointee.sa_family == sa_family_t(AF_INET) {
                dst.withMemoryRebound(to: sockaddr_in.self, capacity: 1) { list.append($0.pointee.sin_addr) }
            }
            p = cur.pointee.ifa_next
        }
        var seen = Set<UInt32>()
        return list.filter { seen.insert($0.s_addr).inserted }
    }

    private static func probeUDP(seconds: Int, emit: @Sendable (FoundServer) -> Void) async {
        let fd = socket(AF_INET, SOCK_DGRAM, 0)
        guard fd >= 0 else { return }
        defer { close(fd) }
        var on: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_BROADCAST, &on, socklen_t(MemoryLayout<Int32>.size))
        var tv = timeval(tv_sec: 0, tv_usec: 300_000)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        let ask = Array(probe.utf8)
        let targets = broadcastAddresses()
        let end = Date().addingTimeInterval(Double(seconds))
        var lastSend = Date.distantPast
        var buf = [UInt8](repeating: 0, count: 512)
        while Date() < end, !Task.isCancelled {
            if Date().timeIntervalSince(lastSend) >= 1.0 {
                lastSend = Date()
                for t in targets {
                    var to = sockaddr_in()
                    to.sin_family = sa_family_t(AF_INET)
                    to.sin_port = probePort.bigEndian
                    to.sin_addr = t
                    _ = withUnsafePointer(to: &to) {
                        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                            sendto(fd, ask, ask.count, 0, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                        }
                    }
                }
            }
            var from = sockaddr_in()
            var len = socklen_t(MemoryLayout<sockaddr_in>.size)
            let n = withUnsafeMutablePointer(to: &from) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { recvfrom(fd, &buf, buf.count, 0, $0, &len) }
            }
            if n > 0 {
                var addr = from.sin_addr
                var text = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
                inet_ntop(AF_INET, &addr, &text, socklen_t(INET_ADDRSTRLEN))
                if let s = parseProbeReply(Data(buf[0..<n]), host: String(cString: text)) { emit(s) }
            }
        }
    }
}
