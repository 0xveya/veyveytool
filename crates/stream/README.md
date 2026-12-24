# veyveytool-stream

Shows a run on stream. The streaming software gets one address,
`http://127.0.0.1:16222/`, and never has to be touched again: the design, the
run and the looks are chosen in the app and every open page follows at once.

- `Stream` serves the page, to this computer only. The page holds one
  WebSocket and connects again by itself when veyveytool was closed.
- `Scene` is what a page shows. Every message has all of it, so a page that
  missed something is right again with the next one.
- `Library` keeps the designs. Adding one copies the page and the files it
  uses.
- `Feed` gives pages made for other hit counters their data the way they know
  it, so they work as they are: AutoHitCounter's think they talk to its
  WebSocket, HitCounterManager's find its data file and are told when it has
  changed. peepoRun writes its page itself, so its look is one of ours.

A design may come from anywhere. Each one has an address of its own
(`<id>.localhost`) and runs in a sandboxed frame, so it can't reach the page
around it, other designs, the app or the streaming software. It can only load
its own files and Google's fonts, and can't send anything anywhere.

## Writing a design

A page is given the scene and its settings, now and whenever they change:

```js
veyveytool.listen(({ scene, style }) => {
  document.body.textContent = `${scene.hits} hits`;
});
```
