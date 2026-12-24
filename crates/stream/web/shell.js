// Holds the only connection to veyveytool and shows the chosen design in a
// frame. The design is a page of its own address that can't reach this one.
"use strict";

// How long a design may take before it's shown anyway.
const PATIENCE = 4000;

let shown;
let coming;
let data;

function show(url) {
  coming?.remove();
  const frame = document.createElement("iframe");
  coming = frame;
  frame.sandbox = "allow-scripts allow-same-origin";
  frame.src = url;
  document.body.append(frame);
  setTimeout(() => reveal(frame), PATIENCE);
}

function reveal(frame) {
  if (frame !== coming) return;
  frame.classList.add("is-ready");
  shown?.remove();
  shown = frame;
  coming = undefined;
}

// The one that's going to be replaced may not know this kind of data.
function send() {
  const frame = coming ?? shown;
  if (frame && data !== undefined) {
    frame.contentWindow?.postMessage({ data }, new URL(frame.src).origin);
  }
}

addEventListener("message", ({ source, data: message }) => {
  const frame = coming ?? shown;
  if (!frame || frame.contentWindow !== source) return;
  if (message === "ready") send();
  if (message === "drawn") reveal(frame);
});

let wait = 250;
let url;

function connect() {
  const socket = new WebSocket(`ws://${location.host}/live${location.search}`);
  socket.onopen = () => (wait = 250);
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if ("data" in message) data = message.data;
    if (message.design && message.design !== url) {
      url = message.design;
      show(url);
    } else {
      send();
    }
  };
  // The last state stays visible until veyveytool is back.
  socket.onclose = () => {
    setTimeout(connect, wait);
    wait = Math.min(wait * 2, 2000);
  };
}

connect();
