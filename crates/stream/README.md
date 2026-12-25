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

Our own designs are one page, `web/list.html`, with a theme each: after
HitCounterManager's pink and classic designs, AutoHitCounter's and peepoRun's
overlays, and a plain one. `web/bar.html` is a single line. Four colors can be
chosen (main, back, hit and clean); `web/colors.js` works out all others from
them, so that everything stays readable. An empty color is the theme's own.
They work from Chromium 103 on, which OBS has since version 30.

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
