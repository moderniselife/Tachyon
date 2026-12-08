import Foundation
import Security

public protocol TokenStore: AnyObject, Sendable {
    func token(for server: String) -> String?
    func setToken(_ token: String?, for server: String)
}

public final class KeychainTokenStore: TokenStore, @unchecked Sendable {
    private let service: String

    public init(service: String = "app.tachyon.token") {
        self.service = service
    }

    private func query(_ server: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: server,
        ]
    }

    public func token(for server: String) -> String? {
        var q = query(server)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    public func setToken(_ token: String?, for server: String) {
        SecItemDelete(query(server) as CFDictionary)
        guard let token, let data = token.data(using: .utf8) else { return }
        var q = query(server)
        q[kSecValueData as String] = data
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        SecItemAdd(q as CFDictionary, nil)
    }
}

public final class MemoryTokenStore: TokenStore, @unchecked Sendable {
    private let lock = NSLock()
    private var values: [String: String] = [:]

    public init() {}

    public func token(for server: String) -> String? {
        lock.lock(); defer { lock.unlock() }
        return values[server]
    }

    public func setToken(_ token: String?, for server: String) {
        lock.lock(); defer { lock.unlock() }
        values[server] = token
    }
}
