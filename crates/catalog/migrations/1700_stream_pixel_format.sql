-- The pixel format ffprobe reports for a video track ("yuv420p", "yuv420p10le", "yuv444p"): how deep its colours are
-- and how they are sampled. Hardware decoders play H.264 only in 8-bit 4:2:0, so the codec's name alone doesn't say
-- whether a device can play it. NULL = probed before this was recorded.
ALTER TABLE streams ADD COLUMN pix_fmt TEXT;
