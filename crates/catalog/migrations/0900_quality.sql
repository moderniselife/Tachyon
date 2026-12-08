-- Quality of every file, derived in SQL so that picking a version stays one indexed query
-- (files_title_available_idx on title_id, then a sort of the handful of files of a title).
-- Probe results (streams) win; the parsed release name fills in what was not probed yet.
-- Nothing is stored on `files`, so the playable-flag triggers (0600) are untouched.

-- '5.1' -> 6, '2.0' -> 2, anything else -> NULL
CREATE OR REPLACE FUNCTION tachyon_channels(layout TEXT) RETURNS INTEGER
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE WHEN layout ~ '^[0-9]+(\.[0-9]+)?$'
                THEN split_part(layout, '.', 1)::int + coalesce(nullif(split_part(layout, '.', 2), '')::int, 0) END
$$;

CREATE OR REPLACE VIEW file_quality AS
SELECT d.file_id, d.title_id, d.source_id, d.path, d.size, d.duration_ms, d.container, d.state, d.edition, d.tier, d.hdr, d.vcodec, d.src,
       d.kbps, d.channels, d.acodec, d.atmos,
       (CASE d.tier WHEN 2160 THEN 400 WHEN 1080 THEN 300 WHEN 720 THEN 200 WHEN 576 THEN 120 WHEN 480 THEN 100 ELSE 150 END
        + CASE d.hdr WHEN 'dv' THEN 60 WHEN 'hdr10+' THEN 55 WHEN 'hdr10' THEN 50 WHEN 'hdr' THEN 45 WHEN 'hlg' THEN 35 ELSE 0 END
        + CASE d.vcodec WHEN 'av1' THEN 30 WHEN 'hevc' THEN 25 WHEN 'vp9' THEN 15 WHEN 'h264' THEN 10 WHEN 'vc1' THEN 5 ELSE 0 END
        + CASE d.src WHEN 'remux' THEN 150 WHEN 'bluray' THEN 120 WHEN 'webdl' THEN 100 WHEN 'webrip' THEN 80
                     WHEN 'hdtv' THEN 60 WHEN 'dvd' THEN 50 WHEN 'sdtv' THEN 30 WHEN 'screener' THEN -200
                     WHEN 'telecine' THEN -300 WHEN 'telesync' THEN -400 WHEN 'cam' THEN -500 ELSE 70 END
        + least(60, coalesce(d.kbps, 0) / 1000)
        + CASE WHEN d.channels >= 8 THEN 20 WHEN d.channels >= 6 THEN 15 WHEN d.channels >= 3 THEN 8 WHEN d.channels = 2 THEN 5 ELSE 0 END
        + CASE WHEN d.acodec IN ('truehd', 'dtshdma', 'dtsx', 'flac', 'pcm') THEN 10 ELSE 0 END
        + CASE WHEN d.atmos THEN 15 ELSE 0 END)::int AS score
FROM (
    SELECT f.id AS file_id, f.title_id, f.source_id, f.path, f.size, f.duration_ms, f.container, f.state,
           nullif(f.release->>'edition', '') AS edition,
           CASE WHEN x.w = 0 THEN NULL WHEN x.w >= 3200 THEN 2160 WHEN x.w >= 1800 THEN 1080
                WHEN x.w >= 1200 THEN 720 WHEN x.w >= 700 THEN 576 ELSE 480 END AS tier,
           coalesce(
               CASE lower(v.hdr) WHEN 'dolby-vision' THEN 'dv' WHEN 'dolby_vision' THEN 'dv' WHEN 'dv' THEN 'dv'
                    WHEN 'hdr10+' THEN 'hdr10+' WHEN 'hdr10plus' THEN 'hdr10+' WHEN 'hdr10' THEN 'hdr10'
                    WHEN 'hlg' THEN 'hlg' WHEN 'hdr' THEN 'hdr' WHEN 'pq' THEN 'hdr' END,
               CASE WHEN jsonb_exists(f.release->'hdr', 'DolbyVision') THEN 'dv'
                    WHEN jsonb_exists(f.release->'hdr', 'Hdr10Plus') THEN 'hdr10+'
                    WHEN jsonb_exists(f.release->'hdr', 'Hdr10') THEN 'hdr10'
                    WHEN jsonb_exists(f.release->'hdr', 'Hdr') THEN 'hdr'
                    WHEN jsonb_exists(f.release->'hdr', 'Hlg') THEN 'hlg' END) AS hdr,
           coalesce(CASE lower(v.codec) WHEN 'avc' THEN 'h264' WHEN 'h265' THEN 'hevc' ELSE lower(v.codec) END,
                    CASE f.release->>'video_codec' WHEN 'H264' THEN 'h264' WHEN 'H265' THEN 'hevc' WHEN 'Av1' THEN 'av1'
                         WHEN 'Vp9' THEN 'vp9' WHEN 'Xvid' THEN 'xvid' WHEN 'Divx' THEN 'divx'
                         WHEN 'Mpeg2' THEN 'mpeg2' WHEN 'Vc1' THEN 'vc1' END) AS vcodec,
           lower(f.release->>'source') AS src,
           CASE WHEN f.duration_ms > 0 THEN f.size * 8 / f.duration_ms END AS kbps,
           coalesce(a.channels, tachyon_channels(f.release->'audio'->>'channels')) AS channels,
           coalesce(CASE WHEN f.release->'audio'->>'codec' IN ('TrueHd', 'DtsHdMa', 'DtsX') THEN lower(f.release->'audio'->>'codec') END,
                    lower(a.codec), lower(f.release->'audio'->>'codec')) AS acodec,
           coalesce((f.release->'audio'->>'atmos')::boolean, false) OR coalesce(f.release->'audio'->>'codec' = 'DtsX', false) AS atmos
    FROM files f
    LEFT JOIN LATERAL (
        SELECT s.codec, s.width, s.height, s.hdr FROM streams s
        WHERE s.file_id = f.id AND s.kind = 'video' ORDER BY s.is_default DESC, s.idx LIMIT 1
    ) v ON true
    LEFT JOIN LATERAL (
        SELECT s.codec, s.channels FROM streams s
        WHERE s.file_id = f.id AND s.kind = 'audio' ORDER BY s.channels DESC NULLS LAST, s.is_default DESC, s.idx LIMIT 1
    ) a ON true
    CROSS JOIN LATERAL (
        SELECT CASE WHEN v.width IS NOT NULL OR v.height IS NOT NULL
                    THEN greatest(coalesce(v.width, 0), coalesce(v.height, 0) * 16 / 9)
                    ELSE coalesce((f.release->>'resolution')::int, 0) * 16 / 9 END AS w
    ) x
) d;
