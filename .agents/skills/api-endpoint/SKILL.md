---
name: api-endpoint
description: Use when adding or changing an HTTP endpoint in the Tachyon server (crates/api). Covers routing, which auth extractor to use, errors, JSON shape and tests.
---

# Add an API endpoint

1. **Module.** Put it in the area's module in `crates/api/src/` (or a new one). A module exposes
   `pub(crate) fn router() -> Router<ApiState>`; merge it in `lib.rs` next to the others. Paths
   use axum 0.7 syntax (`/things/:id`). Check the path isn't taken: `grep -rn '"/your/path' crates/api/src`.
2. **Who may call it.** Take one of:
   - `Authed`: a signed-in profile (`a.user`, `a.profile`, `a.tz_offset`);
   - `AdminAuthed`: admins only;
   - `DiagAuthed`: admins and the look-only diagnostics account (for things a support bot should see).
   Read-only accounts can only send GET unless the path is listed in `admin::read_only_may`.
   Titles a profile can't see (parental limits, language hiding, library access) must stay
   invisible: filter ids through `state.qa(&a).await?.visible(ids)`.
3. **Errors.** Return `ApiError::bad_request / forbidden / not_found / bad_gateway` with a message
   a person can act on. Never put a URL with a key in a message: `e.without_url()` on reqwest errors.
4. **JSON.** camelCase, ids as strings, times as RFC 3339. Adding a field is fine; renaming or
   removing one breaks older apps.
5. **Outside services.** Rate-limit and cache (see `music_requests::mb`), send an honest
   User-Agent, and time out (20 s).
6. **Tests.** Pure logic gets unit tests in the module. The endpoint gets an integration test in
   `crates/api/tests/` (the `T` helper in `people.rs` makes a fresh database and an admin).
7. **Docs.** Add it to `docs/api.md` if apps outside this repo might call it.
