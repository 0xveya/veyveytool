// A classic script can load beside a file: page in OBS even where fetch can't.
// Wait for one read to finish before starting the next. Keep the last frame
// through a missing file, a restart or an update.
"use strict";
const veyveytool = {
  listen(draw) {
    let last;
    const css = document.createElement("style");
    document.head.append(css);
    window.showRun = (bar, revision, data) => {
      if (revision === last) return;
      if (bar !== isBar) {
        location.reload();
        return;
      }
      css.textContent = data.style.css || "";
      draw(data);
      last = revision;
    };
    function read() {
      const script = document.createElement("script");
      script.src = "run.js?" + Date.now();
      script.onload = script.onerror = () => {
        script.remove();
        setTimeout(read, 250);
      };
      document.head.append(script);
    }
    read();
  },
};
