# veyveytool-share-code

User data as one line of text that survives being pasted through a chat: JSON,
deflated and base64url encoded behind a prefix that names the format. It's made
of letters, digits, `-` and `+` only, as Discord turns `:run:` into an emoji and
`_` into italics. Codes from before that are still read.

[`workspaces`](../workspaces/README.md) (`vey1-`) and
[`camera`](../camera/README.md) (`vvcam1-`) keep their own prefixes and check
what they read; this crate packs, cleans up pasted text and refuses codes that
are too long or unpack to too much.
