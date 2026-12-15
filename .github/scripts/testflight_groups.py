"""Give a build that was just uploaded to App Store Connect to the external TestFlight groups.

TestFlight hands new builds to internal testers by itself, but an external group (Friends and
family) only gets a build someone adds to it, and an external build has to go through Beta App
Review first. This waits for the build to finish processing, adds it to every external group,
fills in "What to Test", and submits it for review. Apple approves later builds of an approved
version within minutes, usually automatically.

Usage: testflight_groups.py <bundle id> <platform: IOS|TV_OS> <build number> <what to test>
Reads ASC_KEY_ID, ASC_ISSUER_ID and ASC_KEY_PATH from the environment. Prints no secrets.
"""

import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

import jwt  # PyJWT

API = "https://api.appstoreconnect.apple.com/v1"


def token() -> str:
    with open(os.environ["ASC_KEY_PATH"]) as f:
        key = f.read()
    now = int(time.time())
    return jwt.encode(
        {"iss": os.environ["ASC_ISSUER_ID"], "iat": now, "exp": now + 900, "aud": "appstoreconnect-v1"},
        key,
        algorithm="ES256",
        headers={"kid": os.environ["ASC_KEY_ID"], "typ": "JWT"},
    )


def call(method: str, path: str, body=None, ok=(200, 201, 204)):
    url = path if path.startswith("http") else API + path
    req = urllib.request.Request(url, method=method)
    req.add_header("Authorization", "Bearer " + token())
    data = None
    if body is not None:
        data = json.dumps(body).encode()
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, data, timeout=60) as r:
            raw = r.read()
            return r.status, (json.loads(raw) if raw else {})
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            detail = json.loads(raw)
        except ValueError:
            detail = {}
        if e.code in ok:
            return e.code, detail
        return e.code, detail


def errors(detail) -> str:
    return "; ".join(
        f"{e.get('code', '')}: {e.get('detail', e.get('title', ''))}" for e in detail.get("errors", [])
    ) or "no detail"


def main() -> int:
    bundle, platform, number, notes = sys.argv[1:5]
    q = urllib.parse.urlencode({"filter[bundleId]": bundle})
    st, apps = call("GET", f"/apps?{q}")
    if st != 200 or not apps.get("data"):
        print(f"::error::no App Store Connect app for {bundle} ({st} {errors(apps)})")
        return 1
    app = apps["data"][0]["id"]

    # the build shows up a few minutes after the upload, then processes
    q = urllib.parse.urlencode(
        {"filter[app]": app, "filter[version]": number, "filter[preReleaseVersion.platform]": platform}
    )
    build = None
    deadline = time.time() + 45 * 60
    while time.time() < deadline:
        st, found = call("GET", f"/builds?{q}")
        if st == 200 and found.get("data"):
            b = found["data"][0]
            state = b["attributes"].get("processingState")
            if state == "VALID":
                build = b
                break
            if state in ("FAILED", "INVALID"):
                print(f"::error::build {number} ({platform}) is {state} in App Store Connect")
                return 1
            print(f"build {number} ({platform}): {state}")
        else:
            print(f"build {number} ({platform}): not in App Store Connect yet")
        time.sleep(30)
    if build is None:
        print(f"::error::build {number} ({platform}) didn't finish processing in 45 minutes")
        return 1
    bid = build["id"]

    if build["attributes"].get("usesNonExemptEncryption") is None:
        call("PATCH", f"/builds/{bid}", {"data": {"type": "builds", "id": bid,
                                                  "attributes": {"usesNonExemptEncryption": False}}})

    # What to Test, in every language the build has (en-AU and en-US are added if missing)
    st, locs = call("GET", f"/builds/{bid}/betaBuildLocalizations")
    have = {l["attributes"]["locale"]: l["id"] for l in locs.get("data", [])} if st == 200 else {}
    for locale in set(have) | {"en-US"}:
        if locale in have:
            call("PATCH", f"/betaBuildLocalizations/{have[locale]}",
                 {"data": {"type": "betaBuildLocalizations", "id": have[locale], "attributes": {"whatsNew": notes}}})
        else:
            call("POST", "/betaBuildLocalizations",
                 {"data": {"type": "betaBuildLocalizations", "attributes": {"locale": locale, "whatsNew": notes},
                           "relationships": {"build": {"data": {"type": "builds", "id": bid}}}}})

    # Review first: Apple answers 404 to adding a build to an external group until it has been
    # submitted for Beta App Review (seen on builds 46 to 48).
    st, d = call("POST", "/betaAppReviewSubmissions",
                 {"data": {"type": "betaAppReviewSubmissions",
                           "relationships": {"build": {"data": {"type": "builds", "id": bid}}}}})
    if st in (200, 201):
        print(f"build {number} ({platform}) submitted for Beta App Review")
    elif st == 409:
        print(f"build {number} ({platform}) needs no new review: {errors(d)}")
    else:
        print(f"::warning::Beta App Review submission for build {number}: {st} {errors(d)}")

    st, groups = call("GET", f"/apps/{app}/betaGroups?limit=200")
    external = [g for g in groups.get("data", []) if not g["attributes"].get("isInternalGroup")]
    failed = False
    if not external:
        print("No external TestFlight groups: nothing to add the build to.")
        return 0
    for g in external:
        name = g["attributes"].get("name", g["id"])
        added = False
        # Apple sometimes answers 404 for a build that has only just finished processing: try the
        # build's side and the group's side of the link, a few times.
        for attempt in range(int(os.environ.get("ADD_TRIES", "40"))):
            st, d = call("POST", f"/builds/{bid}/relationships/betaGroups",
                         {"data": [{"type": "betaGroups", "id": g["id"]}]})
            if st not in (200, 201, 204):
                st, d = call("POST", f"/betaGroups/{g['id']}/relationships/builds",
                             {"data": [{"type": "builds", "id": bid}]})
            if st in (200, 201, 204):
                added = True
                break
            time.sleep(30)
        if added:
            print(f"build {number} ({platform}) added to {name}")
        else:
            print(f"::error::couldn't add build {number} to {name}: {st} {errors(d)}")
            failed = True

    return 1 if failed else 0


def sweep(bundle: str) -> int:
    """Every recent build Apple has finished setting up for TestFlight (it has its beta details)
    that an external group doesn't have yet: submit it for review and add it. Run every 20 minutes:
    a build only becomes addable some time after it finishes processing."""
    q = urllib.parse.urlencode({"filter[bundleId]": bundle})
    st, apps = call("GET", f"/apps?{q}")
    if st != 200 or not apps.get("data"):
        print(f"::error::no App Store Connect app for {bundle}")
        return 1
    app = apps["data"][0]["id"]
    st, groups = call("GET", f"/apps/{app}/betaGroups?limit=200")
    external = [g for g in groups.get("data", []) if not g["attributes"].get("isInternalGroup")]
    q = urllib.parse.urlencode({
        "filter[app]": app, "sort": "-uploadedDate", "limit": "8",
        "fields[builds]": "version,processingState,expired,buildBetaDetail,preReleaseVersion",
        "include": "buildBetaDetail,preReleaseVersion",
    })
    st, builds = call("GET", f"/builds?{q}")
    inc = {(i["type"], i["id"]): i for i in builds.get("included", [])}
    failed = False
    for g in external:
        st, have = call("GET", f"/betaGroups/{g['id']}/builds?limit=50&fields[builds]=version")
        in_group = {b["id"] for b in have.get("data", [])}
        for b in builds.get("data", []):
            a, rel = b["attributes"], b["relationships"]
            if b["id"] in in_group or a.get("expired") or a.get("processingState") != "VALID":
                continue
            plat = inc.get(("preReleaseVersions", (rel.get("preReleaseVersion", {}).get("data") or {}).get("id")), {})
            plat = plat.get("attributes", {}).get("platform", "?")
            detail = (rel.get("buildBetaDetail", {}).get("data") or {}).get("id")
            if not detail or ("buildBetaDetails", detail) not in inc:
                print(f"build {a['version']} ({plat}): Apple hasn't finished setting it up for TestFlight yet")
                continue
            call("POST", "/betaAppReviewSubmissions",
                 {"data": {"type": "betaAppReviewSubmissions",
                           "relationships": {"build": {"data": {"type": "builds", "id": b["id"]}}}}})
            st, d = call("POST", f"/betaGroups/{g['id']}/relationships/builds",
                         {"data": [{"type": "builds", "id": b["id"]}]})
            if st in (200, 201, 204):
                print(f"build {a['version']} ({plat}) added to {g['attributes'].get('name')}")
            else:
                print(f"::warning::build {a['version']} ({plat}): {st} {errors(d)}")
                failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--sweep":
        sys.exit(sweep(sys.argv[2]))
    sys.exit(main())
