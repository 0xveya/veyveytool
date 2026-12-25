# veyveytool-hit-post

Tells a web address about each hit of a run. What is sent is what
[AutoHitCounter](https://github.com/borgCode/AutoHitCounter) sends, so a page or
bot made for it works with veyveytool too.

- `Post` is one hit and how the run is after it: the split, its hits and those
  of the whole run, the attempt, the best one and the time played.
- `Sender` sends one after the other on its own thread, through `curl`. While an
  address doesn't answer, up to 64 hits wait and later ones are left out.
- `check` tells whether something can be sent to an address.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
