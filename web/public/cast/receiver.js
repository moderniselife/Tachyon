// Tachyon's Chromecast receiver: see receiver.html.
/* global cast, document */
(function () {
  var fw = cast.framework;
  var ctx = fw.CastReceiverContext.getInstance();
  var pm = ctx.getPlayerManager();
  var msgs = fw.messages;

  // Tachyon's HLS is fragmented MP4 (.m4s); say so, or the receiver assumes MPEG-TS.
  pm.setMessageInterceptor(msgs.MessageType.LOAD, function (req) {
    var m = req.media || {};
    var type = (m.contentType || '').toLowerCase();
    var url = m.contentUrl || m.contentId || '';
    if (type.indexOf('mpegurl') >= 0 || /\.m3u8(\?|$)/.test(url)) {
      m.hlsSegmentFormat = msgs.HlsSegmentFormat.FMP4;
      m.hlsVideoSegmentFormat = msgs.HlsVideoSegmentFormat.FMP4;
    }
    // Subtitles in Tachyon's style: white on a soft dark box, readable from the couch.
    if (!m.textTrackStyle) {
      var style = new msgs.TextTrackStyle();
      style.foregroundColor = '#F2F3F5FF';
      style.backgroundColor = '#0B0C10A6';
      style.edgeType = msgs.TextTrackEdgeType.NONE;
      style.fontFamily = 'Geist';
      style.fontGenericFamily = msgs.TextTrackFontGenericFamily.SANS_SERIF;
      style.fontScale = 1.0;
      m.textTrackStyle = style;
    }
    req.media = m;
    return req;
  });

  var idle = document.getElementById('idle-text');
  pm.addEventListener(fw.events.EventType.PLAYER_LOAD_COMPLETE, function () { document.body.classList.add('playing'); });
  pm.addEventListener(fw.events.EventType.MEDIA_FINISHED, function () {
    document.body.classList.remove('playing');
    idle.textContent = 'Ready to play';
  });
  pm.addEventListener(fw.events.EventType.ERROR, function () {
    document.body.classList.remove('playing');
    idle.textContent = 'That didn’t play. Try again from your phone.';
  });

  var options = new fw.CastReceiverOptions();
  options.supportedCommands = msgs.Command.ALL_BASIC_MEDIA | msgs.Command.QUEUE_NEXT | msgs.Command.QUEUE_PREV | msgs.Command.STREAM_TRANSFER;
  // Leave the TV after 10 minutes of nothing playing.
  options.maxInactivity = 600;
  var pc = new fw.PlaybackConfig();
  // a remux of a big file can take a few seconds for its first segment
  pc.segmentRequestHandler = function (r) { r.timeoutInterval = 30000; };
  pc.manifestRequestHandler = function (r) { r.timeoutInterval = 30000; };
  options.playbackConfig = pc;
  ctx.start(options);
})();
