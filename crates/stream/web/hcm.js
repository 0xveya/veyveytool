// HitCounterManager's pages load a file with the data into a frame again and
// again. Here they're told when it has changed.
"use strict";

{
  const later = window.setTimeout.bind(window);
  let isDriven = false;

  // The two that load the file again. Only if the page can be told instead.
  window.setTimeout = (what, ...rest) => {
    const isPolling = typeof what === "function" && /^(RefreshData|Watchdog)$/.test(what.name);
    return isPolling && isDriven ? 0 : later(what, ...rest);
  };

  const CLOCK = /^(update_time|timer_paused)$/;
  const still = (data) =>
    JSON.stringify(data, (key, value) => (CLOCK.test(key) ? undefined : value));
  let shown;

  addEventListener("load", () => {
    // Both are declared in the page's script and can only be reached by name.
    const page = () => {
      try {
        return (0, eval)("typeof DoUpdate === 'function' && iframe") || undefined;
      } catch {
        return undefined;
      }
    };
    veyveytool.listen((data) => {
      const frame = page();
      if (!frame?.contentWindow) return;
      isDriven = true;
      const now = still(data);
      if (now === shown) return;
      shown = now;
      const update = () => {
        frame.contentWindow.data = data;
        (0, eval)("DoUpdate()");
      };
      // Its first file has to be there, or it would replace this.
      if (frame.contentWindow.data) update();
      else frame.addEventListener("load", update, { once: true });
    });
  });
}
