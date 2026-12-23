using System.Diagnostics; using System.Net; using Windows.Media.Core; using Windows.Media.Playback;
var dir = args[0]; var http = new HttpListener(); http.Prefixes.Add("http://127.0.0.1:8099/"); http.Start();
_ = Task.Run(async () => { while (true) { var c = await http.GetContextAsync(); _ = Task.Run(() => Serve(c)); } });
void Serve(HttpListenerContext c) {
  try {
    var p = Path.Combine(dir, Path.GetFileName(c.Request.Url.LocalPath)); using var f = File.OpenRead(p); long a = 0, b = f.Length - 1; var r = c.Request.Headers["Range"];
    c.Response.AddHeader("Accept-Ranges", "bytes"); c.Response.ContentType = "video/x-matroska";
    if (r != null) { var q = r.Replace("bytes=", "").Split('-'); a = long.Parse(q[0]); if (q[1] != "") b = Math.Min(b, long.Parse(q[1])); c.Response.StatusCode = 206; c.Response.AddHeader("Content-Range", $"bytes {a}-{b}/{f.Length}"); }
    c.Response.ContentLength64 = b - a + 1; f.Position = a; var buf = new byte[1 << 18]; long left = b - a + 1;
    while (left > 0) { var n = f.Read(buf, 0, (int)Math.Min(buf.Length, left)); if (n <= 0) break; c.Response.OutputStream.Write(buf, 0, n); left -= n; } c.Response.Close();
  } catch { }
}
string Modes(MediaPlaybackItem it) { var s = ""; for (uint i = 0; i < it.TimedMetadataTracks.Count; i++) s += $"[{it.TimedMetadataTracks[(int)i].TimedMetadataKind} {it.TimedMetadataTracks.GetPresentationMode(i)}]"; return s == "" ? "none" : s; }
async Task Run(string name, string subs, double start) {
  var sw = Stopwatch.StartNew(); int frames = 0, cues = 0; double lastF = 0, gap = 0; string fail = null; var opened = new TaskCompletionSource(); var item = new MediaPlaybackItem(MediaSource.CreateFromUri(new Uri("http://127.0.0.1:8099/" + name)));
  var log = new List<string>();
  item.TimedMetadataTracksChanged += (i, a) => { log.Add($"event {a.CollectionChange} at {sw.ElapsedMilliseconds} ms {Modes(i)}"); };
  var mp = new MediaPlayer { AutoPlay = true, IsVideoFrameServerEnabled = true, IsMuted = false };
  mp.VideoFrameAvailable += (s, a) => { var t = sw.Elapsed.TotalSeconds; if (frames > 0) gap = Math.Max(gap, t - lastF); lastF = t; frames++; };
  mp.SubtitleFrameChanged += (s, a) => cues++;
  mp.MediaOpened += (s, a) => { log.Add($"opened at {sw.ElapsedMilliseconds} ms: {Modes(item)}, audio {item.AudioTracks.Count} selected {item.AudioTracks.SelectedIndex}");
    foreach (var v in item.VideoTracks) log.Add($"video {v.SupportInfo.DecoderStatus} {v.SupportInfo.MediaSourceStatus}"); foreach (var v in item.AudioTracks) log.Add($"audio {v.SupportInfo.DecoderStatus} {v.GetEncodingProperties().Subtype}");
    if (subs != "default") for (uint i = 0; i < item.TimedMetadataTracks.Count; i++) item.TimedMetadataTracks.SetPresentationMode(i, Enum.Parse<TimedMetadataTrackPresentationMode>(subs));
    if (start > 0) mp.PlaybackSession.Position = TimeSpan.FromSeconds(start); opened.TrySetResult(); };
  mp.MediaFailed += (s, a) => { fail = $"{a.Error} 0x{a.ExtendedErrorCode?.HResult:X8} {a.ErrorMessage}"; opened.TrySetResult(); };
  mp.Source = item; await Task.WhenAny(opened.Task, Task.Delay(20000)); var f0 = frames; var p0 = mp.PlaybackSession.Position.TotalSeconds; var t0 = sw.Elapsed.TotalSeconds; gap = 0; await Task.Delay(15000);
  var dt = sw.Elapsed.TotalSeconds - t0;
  Console.WriteLine($"\n== {name} subs={subs} start={start}: {(frames - f0) / dt:0.0} frames/s, longest gap {gap:0.00} s, clock moved {mp.PlaybackSession.Position.TotalSeconds - p0:0.0} s in {dt:0.0} s, state {mp.PlaybackSession.PlaybackState}, subtitle draws {cues}, failed: {fail ?? "no"}");
  foreach (var l in log.ToArray()) Console.WriteLine("   " + l); mp.Dispose();
}
foreach (var f in Directory.GetFiles(dir, "*.mkv").OrderBy(x => x)) { var n = Path.GetFileName(f); await Run(n, "default", 0); if (n.Contains("pgs")) { await Run(n, "PlatformPresented", 25); await Run(n, "Disabled", 25); } else await Run(n, "default", 20); }
