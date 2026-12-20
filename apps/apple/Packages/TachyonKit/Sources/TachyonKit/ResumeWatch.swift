import Foundation

/// What to do when a person pressed play after a pause and nothing starts. After a long pause the player's
/// connections to the server can be dead without it knowing (a phone's Wi-Fi sleeps, a router forgets an idle
/// connection), and it can wait for them for half a minute; pressing pause and play again used to be the cure.
/// So: five seconds without moving, ask the player to play right now; twelve, open the stream again from here.
public enum ResumeWatch {
    public enum Action: Equatable, Sendable { case wait, nudge, reopen }

    public static let nudgeAfter: TimeInterval = 5
    public static let reopenAfter: TimeInterval = 12

    /// `elapsed`: seconds since play was pressed. `moved`: the picture has moved on from where it was.
    /// `nudged`: the player was already asked to play right now.
    public static func next(elapsed: TimeInterval, moved: Bool, nudged: Bool) -> Action {
        if moved { return .wait }
        if elapsed >= reopenAfter { return .reopen }
        if elapsed >= nudgeAfter, !nudged { return .nudge }
        return .wait
    }
}
