# Practice status codes

Paste the whole line in Ctrl+K or run `veyveytool decode V1-BEHDgJxHEw`.
That example shows Elden Ring with No Death on and the Poise viewer in view.
A background pane belongs to another page. Minimized means the desktop
reports the window hidden, which can include a fully covered window.
Sway never reports it.
The app shows a code only once that's switched on. Without veyveytool the code
of what is still on then stays in the game, without viewers.
When the same pane appears twice, the most visible copy wins.

V1 records active commands and viewer states. It contains no player or save
data, and no history. A speed flag means the value differed from normal,
without encoding the multiplier. The checksum catches copying mistakes,
and tells apart letters that look the same (I, l and 1, O and 0), so either
can be typed. It cannot prove that a screenshot or a program is genuine.

After `V1-` comes unpadded URL-safe Base64. Byte zero indexes `GAMES` in
[src/lib.rs](src/lib.rs). The next bytes are the active IDs in ascending order.
For more than 32 IDs, bit 7 of byte zero is set and the list becomes a
32-byte bitmap, low bit first. The last four bytes hold the little-endian
CRC-32 (IEEE) of the preceding bytes.

IDs 0 through 191 index `COMMANDS` by stable command key. Viewer IDs are
192 + 3 × the index in `VIEWERS` + state (0 viewed, 1 background, 2 minimized).
Append new entries only. Retain the slots of retired entries. Use a new
prefix for an incompatible change.
