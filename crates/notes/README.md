# veyveytool-notes

Strategy notes attached to bosses, acts and attacks, with clickable references
(`[[attack:3000]]`, `[[act:224000:1]]`, `[[boss:c2240]]`, `[[image:1]]`,
`[[video:1@1:23]]`), images and videos with start times, and a portable JSON
bundle (images embedded) for export and import that merges by note id and
update time.

A note can be a strat: a moment of a recorded boss fight, with its own copy of
the timing, what the player did and the damage (`Strat`), so it doesn't need the
recording. `NoteBook::strats` lists those against one boss.

Media helpers: `store_media` keeps image bytes in a media folder under a
content-hash name (`img-<hash>.<ext>`, written through a temporary file, the
same picture stored once), `import_image` copies an image file in, and
`resolve_in` looks a note's image up across the current and older media
folders. `export` reads from those folders; `import` stores embedded images
the same way.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). The
`[[wikilink]]` reference syntax draws inspiration from Obsidian and standard
markdown note workflows.
