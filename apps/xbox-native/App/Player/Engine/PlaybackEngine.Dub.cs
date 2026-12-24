// AI dubbing in the player: the dub's audio tracks, switching to them without opening the stream again, and the state line.
// UNVERIFIED on a device: written against Windows MediaPlayer's documented HLS support and only compiled (uwpcheck).
//
// How it fits together. The server lists a dub as extra renditions of the stream's audio group (an "Original" entry that
// has no address because it is the sound in the video, then one entry per mix). Windows shows those as
// MediaPlaybackItem.AudioTracks, so choosing the dub is `AudioTracks.SelectedIndex = n`: the stream is not opened again.
// The stream only carries the dub for the language saved on the profile, so choosing another language saves it
// (PUT /preferences) and plays the film again at the same place. If Windows does not list the renditions (it may not
// accept the "Original" entry without an address), the engine asks once for the server's fallback
// (master.m3u8?originalAudio=separate), where the original is a rendition of its own.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tachyon.Core;
using Tachyon.Core.Playback;
using Tachyon.XboxNative.Services;

namespace Tachyon.XboxNative.Player.Engine
{
    /// <summary>What the Audio menu shows for dubbing.</summary>
    public sealed class DubMenuState
    {
        public List<DubLanguage> Languages { get; set; } = new List<DubLanguage>();
        /// <summary>The language being heard, or null when the original sound plays.</summary>
        public string Active { get; set; }
        /// <summary>"duck" or "voice".</summary>
        public string Mix { get; set; }
        /// <summary>The plain line about the dub (starting, catching up, limit reached...), or null.</summary>
        public string Line { get; set; }
    }

    public sealed partial class PlaybackEngine
    {
        DubLanguages _dubOptions;            // null: dubbing is not offered here (off, not set up, a children's profile, an older server)
        bool _dubOptionsReady;
        bool _itemOpened;
        bool _dubWanted;                     // the dub should be the sound for this film
        bool _dubOn;                         // the player's selected audio track is the dub
        string _dubMix = DubLogic.MixDuck;
        string _dubAskedLanguage;            // a language chosen in the menu that the stream does not carry yet
        bool _dubStarted;
        bool _dubWasReady;
        bool _dubCarry, _dubCarryNext;       // a play again for the same film (audio, version or dub language) keeps the choice
        bool _separateOriginal, _triedSeparate;
        bool _dubSkip;                       // live channels have no dub
        DubStatus _dubStatus;
        string _dubOwnLine;
        CancellationTokenSource _dubPoll;

        /// <summary>Raised (on the UI thread) when the dub's state line or what is playing changed.</summary>
        public event Action DubChanged;

        /// <summary>Dubbing can be chosen here (the server has it on and this profile may use it).</summary>
        public bool DubOffered { get { return _dubOptions != null; } }

        /// <summary>One plain line about the dub, or null.</summary>
        public string DubLine { get { return _dubOwnLine ?? (_dubOn ? DubLogic.StateLine(_dubStatus, _dubWasReady) : null); } }

        /// <summary>The dub is still being made, so the line stays until it is ready.</summary>
        public bool DubBusy { get { return _dubOwnLine == null && _dubOn && _dubStatus != null && _dubStatus.State == DubLogic.StatePreparing; } }

        public DubMenuState DubMenu()
        {
            if (_dubOptions == null || _session == null) return null;
            var streamLang = DubLogic.StreamLanguage(_session.DubTracks);
            return new DubMenuState
            {
                Languages = _dubOptions.Languages,
                Active = _dubOn ? (streamLang ?? _dubAskedLanguage) : null,
                Mix = _dubMix,
                Line = DubLine,
            };
        }

        // ---------- a session began ----------

        /// <summary>Called when a library title's stream is on the player: forgets the last film's dub and asks what is on offer.</summary>
        void DubSessionBegan(PlaySession session, int gen)
        {
            StopDubPoll();
            _itemOpened = false;
            _dubOptionsReady = false;
            _dubOn = false;
            _dubStarted = false;
            _dubWasReady = false;
            _dubStatus = null;
            _dubOwnLine = null;
            var carry = _dubCarry;
            _dubCarry = false;
            var dubs = session == null ? new List<PlayTrack>() : session.DubTracks.ToList();
            if (!carry)
            {
                _dubWanted = dubs.Count > 0;
                _dubAskedLanguage = null;
                _triedSeparate = false;
                _separateOriginal = false;
            }
            else if (_dubWanted && dubs.Count == 0)
            {
                _dubOwnLine = "Dubbing could not be added to this film. The original sound plays.";
                _dubWanted = false;
            }
            DubChanged?.Invoke();
            if (_dubSkip || session == null || !Remote(session) || _externalKind != null || _offlinePath != null) return;
            Quietly(LoadDubOptionsAsync(gen, carry));
        }

        async Task LoadDubOptionsAsync(int gen, bool carry)
        {
            DubLanguages langs = null;
            AiStatus ai = null;
            try
            {
                ai = await _api.AiStatusAsync();
                if (ai != null && ai.Features != null && ai.Features.Dubbing) langs = await _api.DubLanguagesAsync();
            }
            catch (Exception) { }
            if (gen != _openGeneration || _disposed) return;
            _dubOptions = DubLogic.Offered(ai, langs) ? langs : null;
            if (_dubOptions != null && _dubOptions.Preferred != null && !carry) _dubMix = DubLogic.MixOrDefault(_dubOptions.Preferred.Mix);
            _dubOptionsReady = true;
            DubChanged?.Invoke();
            await ApplyDubAsync(gen, false);
        }

        // ---------- the player opened / its tracks changed ----------

        void DubItemOpened(int gen)
        {
            _itemOpened = true;
            if (_item != null)
            {
                _item.AudioTracksChanged += (it, a) => OnUi(() => { if (gen == _openGeneration) Quietly(ApplyDubAsync(gen, false)); });
            }
            Quietly(ApplyDubAsync(gen, false));
            // Windows may list the stream's audio tracks a moment after the media opened: only then is a missing dub a fallback case
            Quietly(ApplyDubLaterAsync(gen));
        }

        async Task ApplyDubLaterAsync(int gen)
        {
            await Task.Delay(2500);
            if (gen != _openGeneration || _disposed) return;
            await ApplyDubAsync(gen, true);
        }

        List<string> PlayerAudioLabels()
        {
            var labels = new List<string>();
            if (_item == null) return labels;
            for (var i = 0; i < _item.AudioTracks.Count; i++)
            {
                var t = _item.AudioTracks[i];
                labels.Add(!string.IsNullOrEmpty(t.Label) ? t.Label : (t.Name ?? ""));
            }
            return labels;
        }

        /// <summary>
        /// Puts the player's audio where it should be: the dub when it is wanted and on offer, else the original (only after the
        /// dub had been on). Safe to call again and again. <paramref name="mayFallBack"/>: when the dub's tracks are missing, ask
        /// for the server's fallback playlist once.
        /// </summary>
        async Task ApplyDubAsync(int gen, bool mayFallBack)
        {
            if (gen != _openGeneration || _disposed || _session == null || _item == null || !_itemOpened || !_dubOptionsReady || _dubOptions == null) return;
            var dubs = _session.DubTracks.ToList();
            if (dubs.Count == 0) return;
            var labels = PlayerAudioLabels();
            if (!_dubWanted)
            {
                if (_dubOn)
                {
                    var original = DubLogic.OriginalOrdinal(labels);
                    if (original >= 0 && _item.AudioTracks.SelectedIndex != original) _item.AudioTracks.SelectedIndex = original;
                    _dubOn = false;
                    StopDubPoll();
                    DubChanged?.Invoke();
                }
                return;
            }
            var track = DubLogic.TrackFor(dubs, _dubMix);
            var ordinal = DubLogic.PlayerOrdinal(labels, dubs, track);
            if (ordinal < 0)
            {
                if (mayFallBack && DubLogic.NeedsSeparateOriginal(labels, dubs))
                {
                    if (!_triedSeparate)
                    {
                        _triedSeparate = true;
                        _separateOriginal = true;
                        RunMarker.Step("the player lists no dub tracks (" + labels.Count + " audio tracks): asking for the separate original");
                        await ReloadAsync();
                        return;
                    }
                    RunMarker.Step("the player lists no dub tracks even with the separate original (" + labels.Count + " audio tracks)");
                    _dubOwnLine = "This device could not switch to the dubbed sound. The original sound plays.";
                    _dubWanted = false;
                    DubChanged?.Invoke();
                }
                return;
            }
            if (_item.AudioTracks.SelectedIndex != ordinal) _item.AudioTracks.SelectedIndex = ordinal;
            var first = !_dubOn;
            _dubOn = true;
            if (!_dubStarted)
            {
                _dubStarted = true;
                await StartDubAsync(gen, track);
            }
            else if (first) DubChanged?.Invoke();
        }

        async Task StartDubAsync(int gen, PlayTrack track)
        {
            var lang = track.Language;
            try
            {
                var s = await _api.DubStartAsync(_session.Id, lang, DubLogic.MixOf(track), PositionMs);
                if (gen != _openGeneration || _disposed) return;
                _dubStatus = s;
            }
            catch (Exception)
            {
                if (gen != _openGeneration || _disposed) return;
                _dubOwnLine = "The dub could not be started. The original sound keeps playing.";
                _dubOn = false;
                DubChanged?.Invoke();
                return;
            }
            DubChanged?.Invoke();
            StartDubPoll(gen);
        }

        // ---------- the state line ----------

        void StartDubPoll(int gen)
        {
            StopDubPoll();
            var cts = new CancellationTokenSource();
            _dubPoll = cts;
            Quietly(PollDubAsync(gen, cts));
        }

        void StopDubPoll()
        {
            var p = _dubPoll;
            _dubPoll = null;
            if (p != null) { try { p.Cancel(); } catch (Exception) { } }
        }

        async Task PollDubAsync(int gen, CancellationTokenSource cts)
        {
            var restarts = 0;
            while (!cts.IsCancellationRequested && gen == _openGeneration && !_disposed)
            {
                var busy = _dubStatus != null && _dubStatus.State == DubLogic.StatePreparing;
                try { await Task.Delay(busy ? 2000 : 6000, cts.Token); } catch (OperationCanceledException) { return; }
                if (cts.IsCancellationRequested || gen != _openGeneration || _disposed || _session == null) return;
                var s = await _api.DubStatusAsync(_session.Id, cts.Token);
                if (cts.IsCancellationRequested || gen != _openGeneration || _disposed) return;
                if (s == null) continue;
                var was = _dubStatus == null ? null : _dubStatus.State;
                if (was == DubLogic.StateReady) _dubWasReady = true;
                _dubStatus = s;
                if (s.State == DubLogic.StateReady) _dubWasReady = true;
                // the server forgot the dub (a restart): ask it to start again, a few times at most
                if ((s.State == "off" || s.State == "idle") && _dubOn && restarts < 3)
                {
                    restarts++;
                    var track = DubLogic.TrackFor(_session.DubTracks.ToList(), _dubMix);
                    if (track != null) { try { _dubStatus = await _api.DubStartAsync(_session.Id, track.Language, DubLogic.MixOf(track), PositionMs, cts.Token) ?? s; } catch (Exception) { } }
                }
                DubChanged?.Invoke();
            }
        }

        // ---------- what the menu does ----------

        /// <summary>
        /// Dub this film into a language (null: back to the original sound for this film; the profile's default is kept).
        /// Same language as the stream carries: the audio track changes, nothing reloads. Another language: it is saved as
        /// the profile's language and the film plays again at the same place.
        /// </summary>
        public async Task SelectDubAsync(string language)
        {
            if (_session == null || _dubOptions == null || _titleId == null) return;
            var gen = _openGeneration;
            _dubOwnLine = null;
            if (string.IsNullOrEmpty(language))
            {
                _dubWanted = false;
                await ApplyDubAsync(gen, false);
                DubChanged?.Invoke();
                return;
            }
            var dubs = _session.DubTracks.ToList();
            if (dubs.Count > 0 && DubLogic.SameLanguage(DubLogic.StreamLanguage(dubs), language))
            {
                _dubWanted = true;
                _dubStarted = false;
                _dubWasReady = false;
                await ApplyDubAsync(gen, true);
                DubChanged?.Invoke();
                return;
            }
            _dubAskedLanguage = language;
            try { await _api.SetDubPreferencesAsync(language: language, mix: _dubMix); }
            catch (Exception)
            {
                _dubAskedLanguage = null;
                _dubOwnLine = "Could not save that choice. Try again.";
                DubChanged?.Invoke();
                return;
            }
            _dubWanted = true;
            _dubOn = false;
            _dubOwnLine = "Starting the dub: the film opens again at the same place.";
            DubChanged?.Invoke();
            await ReloadAsync();
        }

        /// <summary>Voices only, or voices over the original. Changes the track now when the dub is on; remembered for the profile.</summary>
        public async Task SelectDubMixAsync(string mix)
        {
            _dubMix = DubLogic.MixOrDefault(mix);
            Quietly(_api.SetDubPreferencesAsync(mix: _dubMix));
            if (_session == null || _dubOptions == null || !_dubOn) { DubChanged?.Invoke(); return; }
            _dubStarted = false;
            _dubWasReady = false;
            await ApplyDubAsync(_openGeneration, false);
            DubChanged?.Invoke();
        }
    }
}
