#!/bin/bash
# Compiles the native Xbox app's C# against the real UWP reference assemblies, on Linux or macOS,
# in a few seconds. It catches the C# errors CI's UWP build would (sealed types, missing usings,
# APIs UWP doesn't have) without Windows. It doesn't check XAML markup or build a package: CI's
# "Xbox native (UWP build)" job is still the final word.
#
#   apps/xbox-native/tools/uwpcheck.sh            from the repo root (or any worktree)
#
# The first run downloads the .NET 8 SDK (if no dotnet 8+ is installed) and about 90 MB of NuGet
# packages into ~/.cache/tachyon-uwpcheck. Prints errors as path(line,col): error CSxxxx; exit 1 on errors.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); APP=$(dirname "$HERE")
K=${UWPCHECK_CACHE:-$HOME/.cache/tachyon-uwpcheck}; P=$K/pkgs; mkdir -p "$P"
fetch() {  # id version: unzip a NuGet package into $P/id
  [ -d "$P/$1" ] && return
  curl -fsSL "https://api.nuget.org/v3-flatcontainer/$1/$2/$1.$2.nupkg" -o "$P/$1.nupkg"
  mkdir -p "$P/$1.tmp" && (cd "$P/$1.tmp" && unzip -q "../$1.nupkg") && mv "$P/$1.tmp" "$P/$1" && rm "$P/$1.nupkg"
}
# dotnet: one already installed (8 or later), else a private copy
D=$(command -v dotnet || true)
if [ -z "$D" ] || ! "$D" --list-sdks 2>/dev/null | grep -qE '^([89]|[1-9][0-9])\.'; then
  D=$K/dotnet/dotnet
  if [ ! -x "$D" ]; then
    curl -fsSL https://dot.net/v1/dotnet-install.sh -o "$K/dotnet-install.sh"
    bash "$K/dotnet-install.sh" --channel 8.0 --install-dir "$K/dotnet" >/dev/null
  fi
fi
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1
CSC=$(ls -d "$(dirname "$(readlink -f "$D")")"/sdk/*/Roslyn/bincore/csc.dll | sort -V | tail -1)
# the references the UWP project builds against (versions as in Tachyon.XboxNative.csproj)
fetch microsoft.netcore.universalwindowsplatform 6.2.14
fetch microsoft.ui.xaml 2.8.7
fetch win2d.uwp 1.26.0
if [ ! -f "$P/union/Windows.winmd" ]; then  # the Windows 10 SDK's combined API metadata (10.0.19041)
  curl -fsSL https://api.nuget.org/v3-flatcontainer/microsoft.windows.sdk.cpp/10.0.19041.5/microsoft.windows.sdk.cpp.10.0.19041.5.nupkg -o "$P/sdk.nupkg"
  mkdir -p "$P/union" && unzip -q -j -o "$P/sdk.nupkg" 'c/UnionMetadata/10.0.19041.0/Windows.winmd' -d "$P/union" && rm "$P/sdk.nupkg"
fi
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
"$D" build "$APP/Core/Tachyon.Core.csproj" -c Release -o "$W/core" -p:CopyLocalLockFileAssemblies=true -v q -nologo >"$W/core.log" 2>&1 || { grep -E "error" "$W/core.log" | sort -u; exit 1; }
python3 "$HERE/xamlstubs.py" "$APP" "$W/stubs.cs" 2>/dev/null
{ ls "$P"/microsoft.netcore.universalwindowsplatform/ref/uap10.0.15138/*.dll
  echo "$P/union/Windows.winmd"
  echo "$P/microsoft.ui.xaml/lib/uap10.0/Microsoft.UI.Xaml.winmd"
  echo "$P/win2d.uwp/lib/uap10.0/Microsoft.Graphics.Canvas.winmd"
  ls "$W"/core/*.dll
} | sed 's/^/-r:/' > "$W/refs.rsp"
cd "$APP"
find App -name '*.cs' > "$W/src.rsp"
status=0
# A page without a XAML file can't be opened by a Frame: the native build ends the app (it did, for 22 pages).
for page in $(grep -rhoE 'Map<[A-Za-z0-9_.]+>' App --include=*.cs | sed -E 's/Map<(.*\.)?([A-Za-z0-9_]+)>/\2/' | grep -v '^TPage$' | sort -u); do
  grep -rqE "x:Class=\"[A-Za-z0-9_.]*\.$page\"" App --include=*.xaml || { echo "error: $page is opened by a route but has no $page.xaml (see App/Screens/NewHot/NewHotPage.xaml)"; status=1; }
done
"$D" exec "$CSC" -noconfig -nostdlib -nologo -target:library -langversion:7.3 -warn:0 \
  -define:'TRACE;NETFX_CORE;WINDOWS_UWP' -out:"$W/app.dll" @"$W/refs.rsp" App.xaml.cs @"$W/src.rsp" "$W/stubs.cs" \
  > "$W/out.log" 2>&1 || status=1
sed "s#^$APP/##" "$W/out.log" | grep -E "error" | sort -u || true
[ $status = 0 ] && echo "UWP C# check: no errors"
exit $status
