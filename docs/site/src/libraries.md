# Libraries

Libraries sort the files in your sources into shelves: Movies, Shows, Anime, Music, Photos, Books. A library has a **kind**, which decides how its files are read and shown, and **rules**, which decide which files belong to it.

## Kinds

| Kind | What it holds |
| --- | --- |
| `movies` | Films, one title per file or folder. Names are parsed for title and year. |
| `shows` | Series with seasons and episodes (`S01E02`). |
| `anime` | Seasonal and absolute-numbered anime. |
| `mixed` | Movies and shows together, for a folder you have not sorted. |
| `music` | Artists, albums and tracks, read from tags (and LRC lyrics). |
| `photos` | Pictures and short clips, shown as month and day timelines and folder albums. |
| `books` | E-books, comics and audiobooks, with reading progress per profile. |

## Rules

A rule picks files by **source**, **path prefixes** (folders inside the source, written without the source's root) and **excluded prefixes**. `all` takes everything. A library can have several rules, for example the same kind of content on two sources. Prefixes match whole folder names, case-insensitively, with or without a leading slash. Libraries are tried in the order they were created and the first one with a matching rule claims the file, so give each library its own folder: a library that takes a whole source claims everything the libraries after it would have wanted.

```
Library: Movies   rule: source seedbox, prefix Movies, exclude Movies/Trailers
Library: Shows    rule: source seedbox, prefix TV
Library: Music    rule: source nas,     prefix Music
```

Create libraries in **Admin, Libraries**: a rule needs a source or a path prefix (a rule with neither matches nothing). After changing rules, **Refresh** re-evaluates every title. Deleting a library keeps its titles; they become unassigned and are removed from users' access lists.

## Who sees what

Each user can be limited to some libraries and to a maximum rating (**Admin, Users**). In the Tachyon API a title outside a user's libraries is a `404`, never a `403`. Admins see everything.

## Metadata

Artwork, descriptions, cast and crew (with a page per person and their filmography split into what you own and what you do not), keywords, trailers, "more like this" and TMDB collections come from TMDB when `tmdb_api_key` is set (or entered in the first-run setup). Without it titles are named from file names. Music and book covers can optionally be looked up on MusicBrainz, the Cover Art Archive and Open Library (`media.online_lookups`, off by default because it contacts third parties). If you come from Plex, `tachyon metadata plex-import` brings over metadata, ids, artwork and watch history; see `plex_url`, `plex_token` and `plex_path_rules` in [Configuration](configuration.html).
