// Put in front of every design. It gets its data from the page around it.
"use strict";

const veyveytool = (() => {
  // A design has no business with the streaming software.
  try {
    delete window.obsstudio;
    Object.defineProperty(window, "obsstudio", { value: undefined });
  } catch {}

  const around = /^http:\/\/(127\.0\.0\.1|localhost)(:\d+)?$/;
  const { parent } = window;
  let take;
  let data;
  let isDrawn = false;

  // The user's own rules go last, over the design's.
  function dress(css) {
    const id = "own-css";
    let style = document.getElementById(id);
    if (!style && css) {
      style = document.createElement("style");
      style.id = id;
      document.head.append(style);
    }
    if (style && style.textContent !== css) style.textContent = css;
  }

  function give() {
    if (!take || data === undefined) return;
    if (typeof data.style?.css === "string") dress(data.style.css);
    take(data);
    if (isDrawn) return;
    isDrawn = true;
    // After the next frame it's on the screen. A hidden page has none.
    const tell = () => parent.postMessage("drawn", "*");
    requestAnimationFrame(() => requestAnimationFrame(tell));
  }

  addEventListener("message", (event) => {
    if (event.source !== parent || !around.test(event.origin)) return;
    event.stopImmediatePropagation();
    data = event.data.data;
    give();
  });

  return {
    /** Calls `next` with the newest data, now and whenever it changes. */
    listen(next) {
      take = next;
      give();
    },
    ready() {
      if (parent !== window) parent.postMessage("ready", "*");
    },
  };
})();

veyveytool.ready();
