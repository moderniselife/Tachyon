# Requests and approvals

People can ask for films and series the library does not have yet. Tachyon either fulfils the request itself (it searches an indexer and hands a release to your download client, such as SchroDrive) or passes it to Seerr, Overseerr or Jellyseerr, whichever you set up. This page covers who may ask, how approval works and how people are told what happened. Setting up the indexer and download client is on **Admin, Requests**.

## Who can request

On **Admin, Requests**, **Allow requests** switches the feature on. Once it is on, everyone can request unless you say otherwise. Profiles with a rating limit (a parental profile) can browse but cannot request.

Set each person's rights on **Admin, Users & Invites**, under **Requests and issues**:

| Setting | What it allows |
| --- | --- |
| **Request films** | Ask for films. On by default. |
| **Request series** | Ask for series. On by default. |
| **Approve their film requests automatically** | Their film requests skip the approval queue. Off by default. |
| **Approve their series requests automatically** | The same for series. Off by default. |
| **Manage requests** | Approve, decline and edit everyone's requests. Also approves this person's own requests and skips their quotas. |
| **Report issues** | Report a problem with a title. On by default. |
| **Manage issues** | See, comment on and resolve everyone's issues. |
| **Film requests allowed** / **Season requests allowed** | A quota for this person (see below). |

Admins can do all of it. On **Admin, Requests**, **Approve admin requests automatically** (on by default) lets admins' own requests skip the queue.

## Make a request

Open **Requests**, type in **Find a film or series to request**, and choose **Request**. For a series the button says **Request all seasons**. On a show's own page, the missing seasons and episodes can be requested one by one or all together. A show request can be changed while it is waiting for approval.

The page also lists **Your requests** with their status, and **Remove** cancels one. If your quota applies it says how much is left, for example "2 of 5 movie requests left this week".

## Quotas

A quota is a number of requests per number of days. Set the defaults on **Admin, Requests** with **Default film limit** and **Default season limit** (leave them empty for no limit; the number of days starts at 7). Override them for one person under **Users & Invites**.

Films count as one request each. Series count by season, so a request for a whole show counts as one season if no seasons are named. A declined request is given back. Admins and people who manage requests are never limited. When someone reaches their limit, the Request button says "Request limit reached".

## Approval

With **Approve requests automatically** on (under **Handled by**, Tachyon), every request goes straight on. With it off, or for a person without their own automatic approval, a new request waits as **Waiting for approval**.

People who manage requests see a **Needs approval** list at the top of **Requests**. Tick requests, or **Select all**, and choose:

- **Approve**.
- **Decline...**, with an optional reason that the requester is told.
- **Try again**, for a request that failed or got stuck.

Admins can do the same on **Admin, Requests, All requests**, where each row has **Approve** and **Decline**, or **Try again** for failed ones.

A request then moves through **Approved**, **Searching**, **Downloading**, **Partly available** (some seasons or episodes are in) and **Available**. If no release can be found it shows **Not found yet** and Tachyon keeps trying other releases, with growing pauses, and after ten tries waits for someone to **Try again**. When the title turns up in the library the request is marked available. If you use Seerr, approval happens in Seerr instead.

## Notifications

Everyone gets the bell in the web app. It lists what has happened and shows how many are unread. These events are sent:

| Event | Who is told |
| --- | --- |
| A request needs approval | People who manage requests |
| Your request was approved, declined or is available | The requester |
| A request failed | The requester |
| A problem was reported | People who manage issues |
| Someone commented on an issue | The reporter and the people who manage issues |
| An issue was resolved or reopened | The reporter and the people who manage issues |

Nobody is told about their own actions.

Each person chooses what they get in **Settings, Notifications**:

- **Show notifications in the app (the bell)**.
- **Send me email**, with an **Email address**, shown once an admin has set up email.
- **Tell me when**, a list of the events above, each with a tick box. People who do not manage requests or issues do not see the manager events.

Admins set up the ways to deliver them on **Admin, Notifications**:

- **Address of the web app**, used for links in messages, for example `https://tachyon.example.com`.
- **Email**: turn on **Send email** and fill in **Mail server**, **Port**, **Security** (STARTTLS, TLS or none), **Username**, **Password** and **From address**. There is a button to send a test.
- **Discord**: **Post to a Discord channel** with a **Webhook URL** and an optional **Bot name**.
- **Webhook**: **Send a JSON webhook** to a **URL**, with an optional **Authorization header** and a **JSON payload** template. The page lists the variables you can use.

Web push is not offered.

## Report an issue

On a title, choose **Report an issue**. Pick **What's wrong?** (**Video**, **Audio**, **Subtitles** or **Something else**), describe it and choose **Send report**. On an episode the report names the season and episode.

The **Issues** page shows your reports, or everyone's if you manage issues, in **Open** and **Resolved** tabs. Open one to read it and **Comment**. The reporter can **Close issue** and **Reopen** their own; people who manage issues **Resolve**, **Reopen** and **Delete**. Everyone involved is notified of comments and changes of status.
