# Tachyon for Xbox (native, in progress)

A native UWP app (C#, XAML) for Xbox, next to the web wrapper in `apps/xbox` (which keeps shipping
as `Tachyon-Xbox-x64.zip`). This is the empty shell: a start page that says "Native preview", a
router, and one place per area (`App/Shell/RouteTable.cs`) where each screen registers itself.

- `App/` the screens (UWP); `Core/` the API client and models (netstandard2.0, no UI);
  `tests/Tachyon.Core.Tests` unit tests for Core (`dotnet test tests/Tachyon.Core.Tests`).
- The UWP app builds only on Windows (CI: `xbox-native`); Core tests run anywhere (`xbox-native-core`).
- Same package publisher (`CN=Tachyon`) as the wrapper, so the same signing certificate works.
- Nightly asset: `Tachyon-Xbox-Native-x64.zip` (Developer Mode, run `Install.ps1`).
