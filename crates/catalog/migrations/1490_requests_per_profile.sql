-- Requests belong to the profile that made them (the server can count them per account instead):
-- one request per title per profile, where it was one per title per account.
DROP INDEX IF EXISTS media_requests_once_idx;
CREATE UNIQUE INDEX media_requests_once_idx ON media_requests (media_type, tmdb_id, user_id, (coalesce(profile_id, 0)));
