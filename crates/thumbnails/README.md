# veyveytool-thumbnails

Posed attack stills for the Bosses & AI views. A worker thread renders one
480×300 frame per (game install, model, animation, moment) on the GPU when
one opens ([gpu](../gpu) `Frames`, as GIF export does), else with the
[viewport](../viewport) CPU renderer, framed by the model's rest-pose camera.
The default moment is the middle of the first hit window, else 40% of the
clip; `frame_moments()` gives the 8 frames used for hover playback. Requests
are de-duplicated, pixels and failures live in a bounded LRU, and stills are
cached as PNGs under the user cache dir, keyed by a hash that includes
`RENDERER_VERSION`. Each still carries a tight 4:3 `subject` box so small
thumbnails can zoom onto the body. No GPUI dependency; the app paints the BGRA
pixels.
