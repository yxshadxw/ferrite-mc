#!/usr/bin/env python3
"""Downloads public Paper plugins to test against, from Modrinth.

usage: python3 -I tools/plugin_compat/fetch.py OUT_DIR [SLUG...]

Without slugs it takes the ones in `plugins.txt`. The jars stay outside the repository: they belong
to their authors. Every file is checked against the hash the site publishes for it.

What a plugin asks for in the `libraries` of its description goes to `OUT_DIR/files/SLUG/libraries`,
from Maven Central. `run.py` copies `files/SLUG` into the directory of the server, so files that a
plugin downloads by itself (LuckPerms: `plugins/LuckPerms/libs`) can be put there by hand.
"""
import hashlib
import json
import pathlib
import sys
import urllib.error
import urllib.parse
import urllib.request
import xml.etree.ElementTree
import zipfile

MAVEN = "https://repo.maven.apache.org/maven2"
API = "https://api.modrinth.com/v2"
GAME_VERSION = "26.3"


def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "plugin-compat-test"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read()


def newest(slug):
    """The newest release for the game version, or for any version when there is none."""
    query = {"loaders": json.dumps(["paper", "folia", "spigot", "bukkit"])}
    for more in ({"game_versions": json.dumps([GAME_VERSION])}, {}):
        url = f"{API}/project/{slug}/version?{urllib.parse.urlencode({**query, **more})}"
        versions = json.loads(get(url))
        if versions:
            return versions[0]
    return None


def libraries(jar):
    """The coordinates below `libraries:` in a plugin's description."""
    with zipfile.ZipFile(jar) as archive:
        if "plugin.yml" not in archive.namelist():
            return []
        lines = archive.read("plugin.yml").decode().splitlines()
    found = []
    inside = False
    for line in lines:
        if line.startswith("libraries:"):
            inside = True
        elif inside and line.strip().startswith("- "):
            found.append(line.strip()[2:].strip("'\" "))
        elif line.strip():
            inside = False
    return found


def fetch_library(coordinates, repository):
    """Lays a library and the descriptions it builds on out as a local Maven repository."""
    group, name, version = coordinates.split(":")[:3]
    kinds = ["jar", "pom"]
    while group:
        pom = None
        for kind in kinds:
            path = f"{group.replace('.', '/')}/{name}/{version}/{name}-{version}.{kind}"
            file = repository / path
            if not file.exists():
                data = get(f"{MAVEN}/{path}")
                if hashlib.sha1(data).hexdigest() != get(f"{MAVEN}/{path}.sha1").decode().split()[0]:
                    raise ValueError(f"wrong hash of {path}")
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes(data)
            pom = file
        space = "{http://maven.apache.org/POM/4.0.0}"
        parent = xml.etree.ElementTree.parse(pom).getroot().find(space + "parent")
        if parent is None:
            return
        group, name, version = (parent.findtext(space + key) for key in ("groupId", "artifactId", "version"))
        kinds = ["pom"]


def listed():
    lines = pathlib.Path(__file__).with_name("plugins.txt").read_text().splitlines()
    names = (line.split("#")[0].split("|")[0].strip() for line in lines)
    return [name for name in names if name]


def main():
    out = pathlib.Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    slugs = sys.argv[2:] or listed()
    failed = 0
    for slug in slugs:
        try:
            version = newest(slug)
        except urllib.error.HTTPError as error:
            print(f"{slug}: {error}")
            failed += 1
            continue
        if version is None:
            print(f"{slug}: no Bukkit release")
            failed += 1
            continue
        file = next((f for f in version["files"] if f["primary"]), version["files"][0])
        path = out / f"{slug}.jar"
        wanted = file["hashes"]["sha512"]
        if not path.exists() or hashlib.sha512(path.read_bytes()).hexdigest() != wanted:
            data = get(file["url"])
            if hashlib.sha512(data).hexdigest() != wanted:
                print(f"{slug}: wrong hash")
                failed += 1
                continue
            path.write_bytes(data)
        for coordinates in libraries(path):
            fetch_library(coordinates, out / "files" / slug / "libraries")
        print(f"{slug} {version['version_number']} {file['size']} bytes")
    return failed != 0


if __name__ == "__main__":
    sys.exit(main())
