import Foundation
import AVFoundation
import MediaPlayer
import UIKit
import TachyonKit

/// What the lock screen, Control Centre and the Siri Remote can ask of the active audio player.
struct RemoteHandlers {
    var play: (() -> Void)?
    var pause: (() -> Void)?
    var toggle: (() -> Void)?
    var next: (() -> Void)?
    var previous: (() -> Void)?
    var seek: ((Double) -> Void)?
    var skipForward: (() -> Void)?
    var skipBackward: (() -> Void)?
}

/// MPRemoteCommandCenter and MPNowPlayingInfoCenter, shared by the music and audiobook players.
@MainActor
enum NowPlayingCenter {
    static func configureSession() {
        let s = AVAudioSession.sharedInstance()
        try? s.setCategory(.playback, mode: .default)
        try? s.setActive(true)
    }

    static func install(_ h: RemoteHandlers) {
        let c = MPRemoteCommandCenter.shared()
        let all: [MPRemoteCommand] = [c.playCommand, c.pauseCommand, c.togglePlayPauseCommand, c.nextTrackCommand, c.previousTrackCommand,
                                      c.changePlaybackPositionCommand, c.skipForwardCommand, c.skipBackwardCommand]
        for cmd in all { cmd.removeTarget(nil) }

        func bind(_ cmd: MPRemoteCommand, _ handler: (() -> Void)?) {
            cmd.isEnabled = handler != nil
            guard let handler else { return }
            cmd.addTarget { _ in
                Task { @MainActor in handler() }
                return .success
            }
        }
        bind(c.playCommand, h.play)
        bind(c.pauseCommand, h.pause)
        bind(c.togglePlayPauseCommand, h.toggle)
        bind(c.nextTrackCommand, h.next)
        bind(c.previousTrackCommand, h.previous)

        c.changePlaybackPositionCommand.isEnabled = h.seek != nil
        if let seek = h.seek {
            c.changePlaybackPositionCommand.addTarget { event in
                guard let e = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
                let t = e.positionTime
                Task { @MainActor in seek(t) }
                return .success
            }
        }
        c.skipForwardCommand.preferredIntervals = [30]
        c.skipBackwardCommand.preferredIntervals = [15]
        bind(c.skipForwardCommand, h.skipForward)
        bind(c.skipBackwardCommand, h.skipBackward)
    }

    static func clear() {
        let c = MPRemoteCommandCenter.shared()
        for cmd in [c.playCommand, c.pauseCommand, c.togglePlayPauseCommand, c.nextTrackCommand, c.previousTrackCommand,
                    c.changePlaybackPositionCommand, c.skipForwardCommand, c.skipBackwardCommand] as [MPRemoteCommand] {
            cmd.removeTarget(nil)
            cmd.isEnabled = false
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }

    static func update(title: String, artist: String, album: String?, duration: Double, elapsed: Double, rate: Double, artwork: UIImage?) {
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: title,
            MPMediaItemPropertyArtist: artist,
            MPMediaItemPropertyPlaybackDuration: duration,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: elapsed,
            MPNowPlayingInfoPropertyPlaybackRate: rate,
            MPNowPlayingInfoPropertyDefaultPlaybackRate: 1.0,
        ]
        if let album { info[MPMediaItemPropertyAlbumTitle] = album }
        if let artwork {
            info[MPMediaItemPropertyArtwork] = MPMediaItemArtwork(boundsSize: artwork.size) { _ in artwork }
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
    }

    static func loadArtwork(client: TachyonClient, raw: String?) async -> UIImage? {
        guard let url = client.mediaURL(raw, width: 780), let data = await ImageCache.shared.data(for: url) else { return nil }
        return UIImage(data: data)
    }
}
