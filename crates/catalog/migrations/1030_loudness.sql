-- Loudness of a file's main audio track (EBU R128, sampled), for volume levelling.
CREATE TABLE file_loudness (
    file_id         BIGINT      PRIMARY KEY,
    integrated_lufs REAL,
    true_peak_db    REAL,
    error           TEXT,
    measured_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
