# Security

mou may read and change mouse events, so problems are taken seriously.

## Supported versions

Only the [latest release](https://github.com/minhtrii31/mou/releases/latest) gets fixes. mou can update itself.

## Reporting a problem

Please don't describe it in a public issue. Use **[Report a vulnerability](https://github.com/minhtrii31/mou/security/advisories/new)** on GitHub, which only the
maintainer can read. Say which version you use, how to see the problem, and what somebody could do with it.

## What mou does to protect you

- **Updates** are downloaded over HTTPS from this repository. mou installs one only if its size and checksum are right, it is signed with
  mou's own certificate, and it is newer.
- **Network:** only for updates. Nothing about you or your devices is sent.
- **Log:** no keys, commands, or window titles.
- **Keyboard:** mou does not watch it.

mou is not notarized by Apple. Only download it from the releases of this repository.
