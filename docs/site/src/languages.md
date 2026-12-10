# Hiding other-language titles

Libraries pulled from many places often hold copies that are dubbed into a language nobody at home speaks. Tachyon can hide those titles, so browsing, search and home only show what you can watch, and can then help you find an English copy.

This is off until you turn it on, and nothing changes until you do. Only admins see it: **Admin, Languages**.

## Turn it on

On **Admin, Languages**, in **Hide titles that aren't in my languages**, switch the toggle on. Tachyon checks your library in the background and shows how far it has got ("Checking your library... 1,200 left"), then how many titles it hides.

A movie, show or episode is hidden when none of its copies has an audio track in one of your wanted languages. A file with several audio tracks (a MULTi release) is fine as long as one of them is wanted.

Hiding is kept up to date as you go. A new scan, a new copy or a probe re-checks the titles it touches. **Re-check now** runs the whole library again, which is useful after changing rules. It is greyed out while a check is running.

## Wanted languages

The wanted languages are under **Settings** further down the page, in **Wanted audio languages**. A copy needs an audio track in one of them. Hiding applies to foreign originals too (a Korean drama in Korean has no English audio), so use an exempt or custom-language library, or **Mark as fine**, for titles you want in their own language. The older wrong-language list below treats a title's original language as fine, since that is about dubs. Pick at least one, then **Save**.

## How a title is judged

Tachyon never reads your files for this. That matters when a source is slow, rate limited or someone else's server: most of a big library has never been probed, and it is not probed for hiding. Instead each copy is judged from cheap signals, in this order of trust. The first one that says something decides, and Tachyon remembers which one it was (shown in the list below and in the counts).

1. **Audio tracks**: if the copy was probed and its audio tracks name a language, that decides. A wanted language anywhere means it is fine; labelled tracks with none means it is **foreign**.
2. **Release name**: tags in the file and folder names. `GERMAN`, `GER`, `iTALiAN`, `ITA`, `FRENCH`, `TRUEFRENCH`, `VFF`, `VFQ`, `SPANISH`, `ESP`, `CASTELLANO`, `LATINO`, `KOREAN`, `JAPANESE`, `HINDI`, `TAMIL`, `TELUGU`, `RUSSIAN`, `RUS`, `POLISH`, `PL` and `NORDIC` name the audio. `MULTi` and dual audio releases count as fine (they carry the original and usually English), unless they name other languages for a title whose original is not wanted. `SUBBED`, `VOSTFR` and "English subtitles" mean the audio is the original language (the language named is the subtitles, not the audio). `DUBBED` without a language proves nothing.
3. **Folder names**: `kdrama/`, `cdrama/`, `jdrama/`, `asiandrama/`, `korean/`, `german/` and similar. A folder named `anime/` also makes the title anime for the anime rule below.
4. **TMDB's original language**: a file with no tag is the original audio, so an English original counts as English even if it was never probed, and a Korean original counts as Korean. If TMDB says the title also speaks a wanted language, an untagged file could be either, so it is left undecided.
5. **TMDB's origin country**, when TMDB names no original language. Only countries with one language count: a US/France co-production does not.
6. **The rest of the season, then the rest of the show**: an episode with no signal of its own takes the verdict of the decided episodes of its season (when one side has a clear majority), otherwise of its show. A show's verdict is its episodes'.

A movie or episode is hidden only when every copy is foreign. If none is wanted but one cannot be told, the title is **can't be told**: it stays visible and is listed for you to review, because Tachyon would rather show something than hide it by mistake. The count line says why for each one, for example "never probed, no tag in the name, no language from TMDB". A foreign copy also stops being the default version of a title that has others.

A show or season is hidden when everything playable below it is hidden.

TMDB's spoken languages and origin countries are kept the next time a title is refreshed from TMDB; the original language is already there for matched titles.

## Rules

Under **Hiding rules**:

- **Anime**: anime is a title in an Anime library, or a Japanese-original animation.
  - **Allow anime in any language** (the default) never hides it.
  - **Only these languages for anime** hides anime without audio in the languages you tick. It starts with Japanese and English.
- **Per library**: a library such as "World cinema" can be set to **Follow the global rule**, **Never hide (exempt)** or **Its own languages**, with its own ticked languages (at least one).
- **When an English copy arrives**: the title is shown again either way. Choose **Keep the foreign copy under "More ways to watch"** or **Hide the foreign copy from the catalog**. The file on its source is never deleted.

Choose **Save rules**.

## Review what is hidden

Once hiding is on, **Not in your language** lists the hidden movies and shows, with what Tachyon found ("German audio"), which signal decided it, and how many episodes for a show. A show appears when any of its episodes is hidden. For each one:

- **Request English version** asks for an English copy as a normal request (see [Requests and approvals](requests.html)). It needs a TMDB match. For a show it asks for just the hidden episodes. Once a request is open the button says **Requested**.
- **Keep** leaves the title hidden and stops Tachyon suggesting it. It then says "Kept hidden", and **Ask again** undoes that.
- **Mark as fine** shows the title always, whatever its audio. It moves to **Marked as fine**, where **Apply the rules again** reverses it. This works on movies and shows, not single episodes.

**Can't be told** lists the titles no signal could place, with the reason for each. They are shown.

To see hidden titles yourself, switch on **Show hidden languages**. It applies to your admin account in this browser only, and makes the library, search and home include them.

## Request English versions

**Request English versions by language** groups the hidden titles by the language they are in ("German: 212 titles"). **Request all in German** asks for the English version of every hidden title in that language that has not been requested yet. It tells you how many first and asks you to confirm. Titles already requested, kept, marked as fine, or with no TMDB match are skipped. The requests are approved straight away, because you asked.

Every request made this way wants English audio: the release search rules out other languages' releases and prefers ones that say English, even when hiding is off.

### Automatically

Under **Request the English version automatically**, switch the toggle on and Tachyon asks for the English version by itself when a title is hidden because its **file** is in another language but the **title** is English, such as an English film whose only copy is a German dub. A title that is foreign by origin (a Korean drama in Korean) is never requested this way.

- Each title is requested once. A title with an open, failed or declined request is left alone, so there are no duplicates and a decline is respected.
- The request is made as the first admin, through the normal request system: that user's permissions, quota and approval rules apply, and a request that needs approval waits for it.
- **Most automatic requests per hour** caps the rate (default 20).
- It needs requests set to native fulfilment (see [Requests and approvals](requests.html)); the page says so if it is not.

## Hidden titles count as missing

A hidden title counts as missing for requests. On a show's page the missing episodes list includes hidden ones, with a note such as "3 episodes only in German", and a person who can request can ask for the English ones as usual. When an English copy arrives, the next check shows the title again.

The release search also rules out releases in other languages while hiding is on, and always for English-version requests, so they do not fetch the dub you just hid.

## Wrong-language copies

Hiding is separate from the older **Wrong-language copies** list lower on the page, which finds copies of titles you do have where the audio is in an unwanted language and can search for replacements (**Replace**, **Find another**, **Ignore**). **Scan now** at the top refreshes that list.
