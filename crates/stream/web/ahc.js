// AutoHitCounter's page connects to the tool itself. It gets a connection that
// is fed from here.
"use strict";

window.WebSocket = class extends EventTarget {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSING = 2;
  static CLOSED = 3;
  CONNECTING = 0;
  OPEN = 1;
  CLOSING = 2;
  CLOSED = 3;

  readyState = 0;
  bufferedAmount = 0;
  extensions = "";
  protocol = "";
  binaryType = "blob";
  onopen = null;
  onmessage = null;
  onerror = null;
  onclose = null;

  #style;
  #state;
  #time;

  constructor(url) {
    super();
    this.url = String(url);
    // The page sets its handlers after this.
    setTimeout(() => {
      if (this.readyState !== 0) return;
      this.readyState = 1;
      this.#fire(new Event("open"));
      veyveytool.listen((data) => this.#take(data));
    });
  }

  #take({ config, state }) {
    if (this.readyState !== 1) return;
    const { inGameTime, ...rest } = state;
    const [style, still] = [JSON.stringify(config), JSON.stringify(rest)];
    if (style !== this.#style && config) this.#send("config", config);
    // A state is drawn anew, a time only replaces the old one.
    if (still !== this.#state) this.#send("state", state);
    else if (inGameTime !== this.#time) this.#send("igt", inGameTime);
    [this.#style, this.#state, this.#time] = [style, still, inGameTime];
  }

  #send(type, data) {
    this.#fire(new MessageEvent("message", { data: JSON.stringify({ type, data }) }));
  }

  #fire(event) {
    this[`on${event.type}`]?.(event);
    this.dispatchEvent(event);
  }

  send() {}

  close() {
    if (this.readyState > 1) return;
    this.readyState = 3;
    setTimeout(() => this.#fire(new CloseEvent("close", { wasClean: true, code: 1000 })));
  }
};
