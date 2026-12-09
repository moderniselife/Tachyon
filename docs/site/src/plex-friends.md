# Friends' Plex servers

If friends have shared their Plex servers with your Plex account, Tachyon can play from them. Their titles show up in Tachyon next to yours, and a title you have may gain their copy as another way to watch.

Only admins set this up: **Admin, Plex account**.

## Be honest with Plex and with your friends

Tachyon always says who it is. Every request to plex.tv and to a friend's server carries the product name "Tachyon", Tachyon's own client identifier (made once and kept), and a device name of the form `Tachyon (<server name>)`, which is what your friend sees in their server's dashboard. It never pretends to be an official Plex app.

It also goes easy on their servers:

- Catalogs are read in small pages with a pause between requests, one server at a time.
- A full rescan of a server happens at most once a day. Between those, only what changed is read, about every six hours.
- At most a set number of streams run to one friend's server at a time (2 by default).

## Sign in to Plex

On **Admin, Plex account**, in **Account**, choose **Sign in with Plex**. Tachyon opens the Plex sign-in page; approve Tachyon there, using the code shown on the page. Tachyon notices and shows **Linked as** your Plex name.

If you prefer, paste an existing Plex token under **Or paste an existing Plex token** and choose **Link with token**. The token is stored on the server and never shown again.

**Refresh servers** asks plex.tv for the list again (Tachyon also does this hourly). **Unlink** forgets the token. Titles already imported stay, but their friend copies cannot be played until you link again.

## Choose servers and libraries

Under **Friends' servers** you see every server shared with your account, with who shared it ("Shared by ...").

1. Switch a server on. Tachyon connects to it and lists its libraries. Servers start off.
2. Under it, tick the libraries you want. Only movie and show libraries are offered, and none are ticked until you choose. Each shows how many items have been imported.
3. Choose **Import now** to read the catalog straight away, or leave it for the background import.

Each server shows whether it is **Online** (with its response time) or **Offline** and why, how many items are imported, and **Streaming now** when someone is watching from it. Switching a server off removes it as a source and unticks its libraries.

## How their titles show up

A friend's item is matched to your titles by TMDB, IMDb or TVDB id. Then:

- If you already have the title, the friend's file is attached to it as another version. It appears in the version list with the friend's server name in place of a storage location.
- If you do not have it, Tachyon creates a title marked as a friend's.

**Titles only a friend has**, under **Options**, decides where those go:

- **Show in a separate "From friends" library** (the default), so they are never mixed into yours.
- **Mix into my libraries**, next to yours in the library that fits.
- **Don't show; only add friends' copies to titles I have**.

When a title has copies that are not offered by default, a **More ways to watch** button sits next to Play and lists every version with its source, quality and size, so you can pick one. See [Copying to local storage](copy-to-local.html), which uses the same list.

A title that disappears from a friend's server is removed from Tachyon at the next full rescan, along with titles that existed only because of it.

## Options

- **Most streams at once from one friend's server**, from 1 to 20. When it is full, a new start is refused.
- **Let the friend's server convert files my device can't play**: on, the friend's server transcodes when needed. Off, Tachyon reads the whole file and converts it here, which uses more of your bandwidth.

## Built-in channels

A friend's programmes can also air on your channels. Turn on **Allow friends' servers** on a channel, as described in [Built-in channels](channels.html). While one airs it holds one of that friend's stream slots.
