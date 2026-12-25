# veyveytool-emotes

Emotes of [7TV](https://7tv.app), which anything in the app can have as its
icon.

- `Query::parse` tells a link to an emote or its id from text to search for.
  Only links to 7TV count, and only the id in them is used.
- `search` and `lookup` ask 7TV's GraphQL API, version 4
  ([try it](https://7tv.io/v4/gql/playground)). Emotes for adults are left out
  of searches, and the closest names come first.
- `Emote::preview` and `Emote::download` get a picture of it, always as AVIF.
  Its address is built from the emote's id and a known file name, never taken
  from the answer.
- `Shelf` keeps the pictures that are in use in a folder, so they're there
  offline. It also takes AVIF files of one's own.

Requests go through `curl`, need HTTPS, follow no redirects and say nothing
about who makes them. Everything that comes back has a limit: 1 MB for an
answer, 256 KB for a preview, 2 MB for an emote, and what
[`veyveytool-avif`](../avif/README.md) allows.

Emotes belong to the people who made them, so none are in this repository.

Part of [veyveytool](../../README.md).
