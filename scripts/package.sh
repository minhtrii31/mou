#!/bin/zsh
# Make the three assets for a stable GitHub release. Never upload anything here.
set -euo pipefail
source "${0:A:h}/env.sh"
cd "$MOU_APP"
./scripts/build.sh --share
# Spotlight leaves out folders with this ending, so nobody finds a second mou.
app="$MOU_ROOT/.build/share.noindex/mou.app"
codesign --verify --strict --deep --all-architectures -R='identifier "local.mou.app" and certificate leaf = H"10b5151d4f93cd644760f8a64aa0a9c91ab0e3f5"' "$app"
if grep -rqaF "$HOME" "$app" || grep -rqaE 'MOU_UPDATE_URL|MOU_TEST_ALERT|127\.0\.0\.1|localhost' "$app"; then
  echo "The release contains a development path or test endpoint." >&2
  exit 1
fi
version="$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")"
folder="$MOU_ROOT/.build/disk.noindex"
out="$MOU_ROOT/.build/release"
rm -rf "$folder" "$out"
mkdir -p "$folder" "$out"
ditto "$app" "$folder/mou.app"
ln -s /Applications "$folder/Applications"
cp "assets/Read me first.txt" "$folder/"
file="$out/mou-$version.dmg"
hdiutil create -quiet -ov -volname "mou $version" -srcfolder "$folder" -fs HFS+ -format UDZO "$file"
rm -rf "$folder"
hdiutil verify -quiet "$file"

# A separate archive for the updater. It reads only the known files, without mounting a disk image.
(cd "${app:h}" && /usr/bin/zip -X -q -r "$out/mou-$version.zip" mou.app)
/usr/bin/python3 -I - "$out" "$version" <<'PY'
import hashlib, json, pathlib, re, stat, sys, zipfile
out, version = pathlib.Path(sys.argv[1]), sys.argv[2]
data = json.loads(pathlib.Path("assets/release.json").read_text())
if data["version"] != version or not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
    sys.exit("Update the version and notes in assets/release.json.")
for lang in ("en", "vi"):
    s = data[lang]
    if not s.strip() or len(s) > 400 or s.count("\n") > 7 or any(c != "\n" and not c.isprintable() for c in s):
        sys.exit(f"Use 1 to 400 characters in up to 8 lines for {lang}.")
archive = out / f"mou-{version}.zip"
with zipfile.ZipFile(archive) as z:
    required = {f"mou.app/Contents/{name}" for name in (
        "Info.plist", "PkgInfo", "MacOS/mou", "Helpers/mou-uninstall", "_CodeSignature/CodeResources",
        "Resources/Licenses.txt", "Resources/mou.icns", "Resources/en.lproj/InfoPlist.strings",
        "Resources/vi.lproj/InfoPlist.strings")}
    files = [e for e in z.infolist() if not e.is_dir()]
    if (len(files) != len(required) or {e.filename for e in files} != required
            or any(not e.file_size or not stat.S_ISREG(e.external_attr >> 16) for e in files)):
        sys.exit("These files do not match the layout understood by the updater.")
    if z.testzip() or sum(f.file_size for f in z.infolist()) > 64*1024**2 or archive.stat().st_size > 32*1024**2:
        sys.exit("The archive is damaged or too large.")
feed = {k:data[k] for k in ("version","en","vi")}
feed.update(size=archive.stat().st_size, sha256=hashlib.sha256(archive.read_bytes()).hexdigest())
(out / "update.json").write_text(json.dumps(feed, ensure_ascii=False, indent=2) + "\n")
PY
dest="$MOU_ROOT/dist/releases/v$version"
mkdir -p "$dest"
mv "$out/mou-$version.dmg" "$out/mou-$version.zip" "$out/update.json" "$dest/"
rmdir "$out"
echo "Attach these three files to GitHub Release v$version:"
(cd "$dest" && pwd && shasum -a 256 "mou-$version.dmg" "mou-$version.zip" update.json)
