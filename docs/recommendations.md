# Recommendations

How Home and Discover choose titles for a profile (`crates/api/src/discover.rs`).

## Signals

- **Watching**: a show counts for how much it was watched (about 0.8 + 0.7·ln(1 + episodes), at
  most 5), a finished film 1.5. Old watches fade: full weight for two months, 0.7 to six months,
  0.45 to a year, 0.25 to two years, 0.15 after that.
- **Hearts and ratings**: a heart is +3; ratings run from about −2.3 (2/10) to +3 (10/10). Hearted
  or well-rated seeds are "Because you loved …", the rest "Because you watched …".
- **Taste picks** (onboarding genres): loved genres +2, "not for me" −3.
- **Dismissals** sink a title; opening a title page is a small plus.

## Ranking

Each library title the profile hasn't seen scores:
similarity to the seeds (TMDB similar/recommended), genre affinity, quality (TMDB rating),
freshness, how known it is in the library, and a little daily noise.

- **Freshness** (YouTube's "users prefer newer content"): a show's latest episode or a film's release.
  The last 3 years +0.5, the last 8 +0.2. Anything more than 10 years older than what the profile
  usually watches loses up to 4. Rows keep at most two such old titles.
- **Children's titles** (TV-Y/Y7/G cartoons, PG animated family films): on a profile that isn't
  mostly children's, they're matched only on what the children watch and kept to a "For the kids" row,
  out of the billboard, Top picks and the other rows. On a mostly grown-up profile, or with
  **Grown-ups only** on (Settings), they're left out and the children's history doesn't count.
- **Calibration** (Steck, Netflix, RecSys 2018): Top picks are re-ranked greedily so their genre mix
  matches what the profile watches (λ = 0.8), so the biggest interest doesn't crowd out the rest.

## The billboard

The best-suited library title from today's real Top 10s (Netflix's own, MDBList's daily Top 10s),
labelled "#2 on Netflix in Australia today". TMDB "popular" charts never count as trending. With no
match, it's the top recommendation.

## Seasonal titles

Titles are marked from their TMDB keywords and genres (`christmas`, `holiday`, `halloween`, `easter`,
`valentine's day`; a title's own words only when it has no keywords stored) in `crates/api/src/seasons.rs`.
Christmas is on 1 Nov to 25 Dec, Halloween in October, Easter for the three weeks up to Easter Sunday,
Valentine's 1 to 14 Feb; dates follow Australia/Sydney (`season_today`). In season a title gets a small
boost. Out of season it leaves Home's billboard, Top picks and recommendation rows, and no longer works
as a "because you watched" seed. Search, libraries, My List and Continue watching are untouched.

## Replaying a real profile

`crates/api/tests/replay.rs` lays out Home from an export of one profile, to see what someone
actually gets. Export with psql (items: library movies and shows; watched: the profile's watch
state rolled up to shows; favs, ratings, taste) into JSON, then:

```
TACHYON_REPLAY=/path/replay.json cargo test -p tachyon-api --test replay -- --ignored --nocapture
```

An export holds a person's viewing history: keep it on your machine and never commit one.
