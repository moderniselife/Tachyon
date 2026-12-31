import Foundation

/// What a person can pick for the player's sleep timer. The same choices and words are in every app
/// (apps/android .../util/SleepAndWatch.kt, web/src/lib/sleepAndWatch.ts, apps/xbox-native .../SleepAndWatch.cs).
public enum SleepChoice: Int, CaseIterable, Identifiable, Sendable {
    case off, endOfItem, min15, min30, min45, min60, min90

    public var id: Int { rawValue }

    public var minutes: Int {
        switch self {
        case .min15: return 15
        case .min30: return 30
        case .min45: return 45
        case .min60: return 60
        case .min90: return 90
        default: return 0
        }
    }

    /// `film`: a film or other single item says "When it ends" instead of "After this episode".
    public func label(film: Bool = false) -> String {
        switch self {
        case .off: return "Off"
        case .endOfItem: return film ? "When it ends" : "After this episode"
        default: return "\(minutes) minutes"
        }
    }
}

public enum SleepWords {
    public static let ended = "Sleep timer ended. Playback paused."
    public static let noAnswer = "Nobody answered, so playback was stopped."
}

/// The sleep timer of one play (dropped when the player is left). "After this episode" fires when the current
/// episode or film ends; minutes fire that long after they were picked, whatever is playing.
public struct SleepTimer: Equatable, Sendable {
    public private(set) var choice: SleepChoice = .off
    private var setAt = Date.distantPast

    public init() {}

    public mutating func set(_ c: SleepChoice, now: Date = Date()) { choice = c; setAt = now }
    public mutating func clear() { choice = .off }

    /// A timed choice has run out.
    public func isDue(now: Date = Date()) -> Bool {
        choice.minutes > 0 && now.timeIntervalSince(setAt) >= Double(choice.minutes) * 60
    }

    /// The episode or film just ended: "After this episode" and a spent timer both mean stop here.
    public func stopsAtEnd(now: Date = Date()) -> Bool { choice == .endOfItem || isDue(now: now) }

    public func minutesLeft(now: Date = Date()) -> Int? {
        guard choice.minutes > 0 else { return nil }
        let left = Double(choice.minutes) * 60 - now.timeIntervalSince(setAt)
        return max(0, Int((left / 60).rounded(.up)))
    }

    public func label(now: Date = Date()) -> String? {
        switch choice {
        case .off: return nil
        case .endOfItem: return "Sleep: end of episode"
        default: return "Sleep: \(minutesLeft(now: now) ?? 0) min"
        }
    }
}

/// "Are you still watching?": counts episodes that started by themselves in a row. Any press or touch in the player
/// starts the count again. After `limit` of them the next one waits for an answer instead of starting.
public struct StillWatching: Equatable, Sendable {
    public static let defaultLimit = 3
    public static let choices = [2, 3, 4, 5, 6, 8, 10, 12]
    /// Seconds to wait for an answer.
    public static let answerSeconds = 60

    public static let askKey = "tachyon.stillWatching.ask"
    public static let limitKey = "tachyon.stillWatching.limit"

    public static func valid(_ n: Int) -> Int { choices.contains(n) ? n : defaultLimit }

    /// Settings > Playback: on unless switched off, and 3 unless another number was picked.
    public static func load(_ defaults: UserDefaults = .standard) -> StillWatching {
        StillWatching(enabled: defaults.object(forKey: askKey) as? Bool ?? true,
                      limit: valid(defaults.object(forKey: limitKey) as? Int ?? defaultLimit))
    }

    public var enabled: Bool
    public var limit: Int
    public private(set) var autoplayed = 0

    public init(enabled: Bool = true, limit: Int = StillWatching.defaultLimit) {
        self.enabled = enabled
        self.limit = limit
    }

    /// The person did something in the player.
    public mutating func interact() { autoplayed = 0 }

    /// The next episode is about to start by itself: true means ask first.
    public var shouldAsk: Bool { enabled && autoplayed >= max(1, limit) }

    /// The next episode started by itself.
    public mutating func autoplayStarted() { autoplayed += 1 }

    /// Take the settings without losing the count.
    public mutating func apply(_ s: StillWatching) { enabled = s.enabled; limit = s.limit }
}

/// The native Apple TV player draws its own controls, so the app can't see a press. A pause, or a jump away from
/// where the picture should be by now, means somebody used the remote.
public struct PlayerActivityGuess: Sendable {
    private var last: (seconds: Double, at: Date, playing: Bool)?

    public init() {}

    /// Start again for a new item: the first report only sets the baseline.
    public mutating func reset() { last = nil }

    /// Feed it every report; true when it looks like a person did something.
    public mutating func observe(seconds: Double, playing: Bool, at: Date = Date()) -> Bool {
        defer { last = (seconds, at, playing) }
        guard let p = last else { return false }
        if p.playing != playing { return true }
        let expected = p.seconds + (p.playing ? at.timeIntervalSince(p.at) : 0)
        return abs(seconds - expected) > 5
    }
}
