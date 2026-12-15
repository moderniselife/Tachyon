-- Requests the server made by itself (English copies of hidden titles) are nobody's: they
-- count as "requested" for everyone and show under no profile.
UPDATE media_requests SET profile_id = NULL WHERE detail = 'English copy wanted (automatic)';
