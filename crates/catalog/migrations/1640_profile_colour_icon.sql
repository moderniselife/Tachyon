-- A profile's colour and icon, chosen in Edit profile and shown on Who's watching, the profile
-- switcher and Settings. Both are NULL until someone picks: the API then shows a colour derived from
-- the profile's id (one of the eight in crates/api/src/parental.rs) and the first letter of its name,
-- so existing profiles need nothing done to them. `icon` is one emoji from a fixed set.
ALTER TABLE profiles ADD COLUMN color TEXT;
ALTER TABLE profiles ADD COLUMN icon TEXT;
