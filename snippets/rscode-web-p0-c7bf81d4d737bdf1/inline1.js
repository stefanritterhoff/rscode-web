
const HOST = "rscode-a11y";
const TEXT = "rscode-a11y-text";
const POSITION = "rscode-a11y-position";

let built = null;

function set(element, name, value) {
  element.style.setProperty(name, value);
}

// One kind of announcement, as base/browser/ui/aria/aria.ts builds it: two containers, because a
// message that repeats has to be written somewhere the screen reader has not already read.
function announceContainers(kind) {
  return [0, 1].map(function () {
    const node = document.createElement("div");
    node.className = "rscode-a11y-region " + kind;
    if (kind === "alert") {
      node.setAttribute("role", "alert");
    } else {
      node.setAttribute("aria-live", "polite");
    }
    node.setAttribute("aria-atomic", "true");
    return node;
  });
}

// The element gpui_web focused: its hidden IME textarea, which is where the keydown listener that
// feeds the app lives. Found by shape rather than by id, because that element is the platform's.
function input() {
  const active = document.activeElement;
  if (active && active.tagName === "TEXTAREA" && active.id !== TEXT) return active;
  for (const element of document.querySelectorAll("body > textarea")) {
    if (element.id !== TEXT) return element;
  }
  return null;
}

function place(nodes) {
  const canvas = document.querySelector("canvas");
  const rect = canvas
    ? canvas.getBoundingClientRect()
    : { left: 0, top: 0, width: globalThis.innerWidth, height: globalThis.innerHeight };
  const insets = nodes.insets;
  const key = [rect.left, rect.top, rect.width, rect.height, insets.left, insets.top, insets.right, insets.bottom].join(",");
  if (nodes.placed === key) return;
  nodes.placed = key;
  set(nodes.text, "left", rect.left + insets.left + "px");
  set(nodes.text, "top", rect.top + insets.top + "px");
  set(nodes.text, "width", Math.max(1, rect.width - insets.left - insets.right) + "px");
  set(nodes.text, "height", Math.max(1, rect.height - insets.top - insets.bottom) + "px");
}

function ensure() {
  if (built) return built;

  const host = document.createElement("div");
  host.id = HOST;
  // Fixed, so it is out of the page's flow and cannot move the canvas; transparent to the
  // pointer, so every mouse event the canvas had it still gets. Not `display: none` and not
  // `visibility: hidden`: those take the subtree out of the accessibility tree, which is the one
  // place this layer has to be in.
  set(host, "position", "fixed");
  set(host, "inset", "0");
  set(host, "margin", "0");
  set(host, "padding", "0");
  set(host, "border", "0");
  set(host, "pointer-events", "none");

  // The accessible surface itself: textAreaEditContext.ts's attributes on a textarea that holds
  // the buffer's text and the caret's place in it.
  const text = document.createElement("textarea");
  text.id = TEXT;
  text.setAttribute("role", "textbox");
  text.setAttribute("aria-multiline", "true");
  text.setAttribute("aria-roledescription", "editor");
  text.setAttribute("aria-required", "false");
  text.setAttribute("aria-autocomplete", "none");
  text.setAttribute("aria-describedby", POSITION);
  text.setAttribute("spellcheck", "false");
  text.setAttribute("autocapitalize", "off");
  // A mirror, not an input: the canvas owns the text, so the browser must never edit this one.
  text.readOnly = true;
  // Out of the tab order until screen reader optimised mode asks for it: with the mode off the
  // canvas keeps the keyboard, and a Tab stop that swallowed keys would be a broken editor.
  text.tabIndex = -1;
  set(text, "position", "absolute");
  set(text, "margin", "0");
  set(text, "padding", "0");
  set(text, "border", "0");
  set(text, "resize", "none");
  set(text, "overflow", "hidden");
  set(text, "background", "transparent");
  set(text, "color", "transparent");
  set(text, "caret-color", "transparent");
  set(text, "font", "inherit");
  set(text, "white-space", "pre");
  // Opacity zero hides it from the eye and not from the accessibility tree, which still exposes
  // the value, the label and the selection.
  set(text, "opacity", "0");
  set(text, "pointer-events", "none");

  // What `aria-describedby` reads out with the label: the caret's line and column, kept in step
  // with the status bar's "Ln x, Col y".
  const position = document.createElement("div");
  position.id = POSITION;
  set(position, "position", "absolute");
  set(position, "width", "1px");
  set(position, "height", "1px");
  set(position, "overflow", "hidden");
  set(position, "clip-path", "inset(50%)");
  set(position, "white-space", "nowrap");

  // aria.css: `.monaco-aria-container { position: absolute; left: -999em; }`, "try to hide from
  // window but not from screen readers".
  const regions = document.createElement("div");
  set(regions, "position", "absolute");
  set(regions, "left", "-999em");
  set(regions, "top", "0");
  const alerts = announceContainers("alert");
  const statuses = announceContainers("status");
  for (const node of alerts) regions.appendChild(node);
  for (const node of statuses) regions.appendChild(node);

  host.appendChild(text);
  host.appendChild(position);
  host.appendChild(regions);
  document.body.appendChild(host);

  // While the mirror holds the DOM focus, the platform's hidden input is not the one receiving
  // keys: forward them to it, so a screen reader user who tabbed into the mirror still types into
  // the editor. `gpui_web` reads `KeyboardEvent.key` and the modifier flags, which a synthetic
  // event carries; Tab is left alone so the mirror can be left again.
  text.addEventListener("keydown", function (event) {
    if (text.tabIndex < 0 || event.key === "Tab") return;
    const target = input();
    if (!target) return;
    event.preventDefault();
    target.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: event.key,
        code: event.code,
        ctrlKey: event.ctrlKey,
        shiftKey: event.shiftKey,
        altKey: event.altKey,
        metaKey: event.metaKey,
        repeat: event.repeat,
        bubbles: true,
        cancelable: true,
      }),
    );
  });

  built = {
    text: text,
    position: position,
    alerts: alerts,
    statuses: statuses,
    insets: { left: 0, top: 0, right: 0, bottom: 0 },
    placed: "",
    spoken: { alert: 0, status: 0 },
  };
  globalThis.addEventListener("resize", function () {
    if (built) {
      built.placed = "";
      place(built);
    }
  });
  return built;
}

// What changes between frames, as one JSON object built by a11y.rs: the label, the selection
// offsets, the line and column, whether the mode is on and whether the editor is the surface it
// describes at all. The text travels as its own argument, so no buffer of a file has to be escaped.
export function rscodeA11yUpdate(state, text) {
  const nodes = ensure();
  const next = JSON.parse(state);
  nodes.insets = next.insets;
  place(nodes);

  if (nodes.text.getAttribute("aria-label") !== next.label) {
    nodes.text.setAttribute("aria-label", next.label);
  }
  if (nodes.position.textContent !== next.position) {
    nodes.position.textContent = next.position;
  }
  // A surface that describes nothing - no tab open, or the diff view, the settings editor or the
  // keybindings editor in the editor's column - leaves the accessibility tree rather than
  // describing the wrong document.
  if (next.shown) {
    nodes.text.removeAttribute("aria-hidden");
  } else {
    nodes.text.setAttribute("aria-hidden", "true");
  }
  nodes.text.tabIndex = next.mode && next.shown ? 0 : -1;
  if (nodes.text.value !== text) {
    nodes.text.value = text;
  }
  if (nodes.text.selectionStart !== next.start || nodes.text.selectionEnd !== next.end) {
    nodes.text.setSelectionRange(next.start, next.end, next.backward ? "backward" : "forward");
  }
}

// aria.ts `alert`/`status`: the message into one container, a repeat into the other, and the
// visibility flip that makes a screen reader read a message it has already said.
export function rscodeA11yAnnounce(alert, message) {
  const nodes = ensure();
  const kind = alert === 1 ? "alert" : "status";
  const pair = alert === 1 ? nodes.alerts : nodes.statuses;
  let index = nodes.spoken[kind];
  if (pair[index].textContent === message) {
    pair[index].textContent = "";
    index = 1 - index;
  }
  const target = pair[index];
  target.textContent = message;
  target.style.visibility = "hidden";
  target.style.visibility = "visible";
  nodes.spoken[kind] = index;
}
