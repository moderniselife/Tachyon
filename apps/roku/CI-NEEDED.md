# CI needed for the Roku app (Joe to apply)

The Roku scaffold adds no CI, because a pull request from the beta bot may not touch `.github/`
(workflows run with the repository's secrets). Please add the job below to
`.github/workflows/ci.yml`. It needs no secrets and no Roku: it runs `apps/roku/tools/rokucheck.sh`
(compile, lint, Rooibos specs compile, logic tests with brs).

## 1. In the `detect` job

Add an output, a default and a check, next to the `xbox_native` ones:

```yaml
    outputs:
      roku: ${{ steps.detect.outputs.roku }}
```

```bash
          roku=false
          if [ -f apps/roku/manifest ]; then roku=true; fi
          echo "roku=$roku" >> "$GITHUB_OUTPUT"
```

## 2. The job

```yaml
  roku:
    name: Roku (compile, lint, logic tests)
    needs: detect
    if: needs.detect.outputs.roku == 'true'
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node-version: 22
          cache: npm
          cache-dependency-path: apps/roku/package-lock.json
      - run: apps/roku/tools/rokucheck.sh
      - run: apps/roku/tools/package.sh
      - uses: actions/upload-artifact@v4
        with:
          name: roku-app
          path: apps/roku/out/tachyon-roku.zip
          if-no-files-found: error
```

## 3. The "review with care" check

In the `sensitive` job's `git diff --name-only` path list, add `apps/roku/package.json`,
`apps/roku/package-lock.json` and `apps/roku/bsconfig*.json`, as `web/package.json` and the other
project files are there.

## 4. Path filters

CI today has no path filters (every push runs the `detect` job and the jobs whose app exists). If one is
added later, include `apps/roku/**` and `docs/**` for this job.

## 5. Later: the nightly asset

`apps.yml` can publish `Tachyon-Roku.zip` on the nightly release by running `tools/package.sh` and
uploading `out/tachyon-roku.zip`; then add a row to the table in `docs/install-apps.md`.
