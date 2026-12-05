// Background saves (decision "Optimistic background updates and live skill placement
// toggles"). A form marked data-optimistic changes the page at once and saves in the
// background, one request at a time per form action, so quick clicks never race and are
// never dropped. A status pill says Saving…, then Synced (background sync sent it) or
// Saved, and asks for the passkey tap only when the hub answers that the change needs one.
// A refused change puts the page back as it was and says why. Without this script (or
// without fetch) every form posts the plain way.
//
// Markup it reads:
//   form[data-optimistic]            a switch form: its [role=switch] flips at once, and its
//                                    [data-flip] fields ("on" 0/1, "mode" on/off) follow
//   form[data-optimistic="autosave"] settings: each change of a field inside saves the form;
//                                    its Save button still posts the plain way
//   [data-optimistic-group=<id>]     the switch forms of one skill; [data-optimistic-all]
//                                    marks its "every agent" switches
//   [data-optimistic-scope=<id>]     "All on"/"All off" for every skill inside element <id>
//   [data-refresh="<id> …"]          elements read again from the hub once all is saved
//   [data-follow]                    the change moves the item: go to the hub's next page
// While anything is on its way, <html> carries data-saving.
(function () {
  if (window.mixtapeOptimistic || !window.fetch || !window.URLSearchParams || !window.DOMParser) return;
  window.mixtapeOptimistic = true;

  var queues = {};
  var touched = {};
  function fresh() { return { sent: false, passkey: false, saved: false, failed: false, kept: {} }; }
  var round = fresh();
  var pillEl = null;
  var fadeTimer = null;
  // Set when the page leaves on purpose (a plain form post, a page the hub asked for).
  var leaving = false;
  // Called once nothing is on its way.
  var waiters = [];
  function go(url) {
    leaving = true;
    location.assign(url);
  }

  // ------------------------------------------------------------ the status pill

  function pill() {
    if (pillEl) return pillEl;
    pillEl = document.createElement("div");
    pillEl.className = "opt-status";
    pillEl.setAttribute("role", "status");
    pillEl.setAttribute("aria-live", "polite");
    pillEl.setAttribute("data-optimistic-status", "");
    pillEl.hidden = true;
    var dot = document.createElement("span");
    dot.className = "opt-dot";
    dot.setAttribute("aria-hidden", "true");
    var text = document.createElement("span");
    text.className = "opt-text";
    var button = document.createElement("button");
    button.type = "button";
    button.className = "button-plain";
    button.hidden = true;
    pillEl.appendChild(dot);
    pillEl.appendChild(text);
    pillEl.appendChild(button);
    document.body.appendChild(pillEl);
    return pillEl;
  }

  // state: saving, synced, saved, passkey or error. Synced and Saved fade on their own.
  function say(state, message, action) {
    var p = pill();
    clearTimeout(fadeTimer);
    p.classList.remove("fading");
    p.hidden = false;
    p.setAttribute("data-state", state);
    p.querySelector(".opt-text").textContent = message;
    var button = p.querySelector("button");
    button.hidden = !action;
    button.onclick = action ? action.run : null;
    if (action) button.textContent = action.label;
    if (state === "synced" || state === "saved") fadeTimer = setTimeout(fade, 1500);
    if (state === "error") fadeTimer = setTimeout(fade, 8000);
  }
  function fade() {
    if (!pillEl) return;
    pillEl.classList.add("fading");
    fadeTimer = setTimeout(function () { pillEl.hidden = true; pillEl.classList.remove("fading"); }, 320);
  }

  // ------------------------------------------------------------ switches

  function isOn(sw) { return sw.getAttribute("aria-checked") === "true"; }
  function switchOf(form) { return form.querySelector('[role="switch"]'); }
  // What a form posts next for a switch now showing `on`: "on" fields 0/1, "mode" off/on.
  function nextValue(name, on) {
    if (name === "on") return on ? "0" : "1";
    return on ? "off" : "on";
  }

  function setSwitch(sw, on, undo) {
    if (!sw || isOn(sw) === on) return;
    var was = isOn(sw);
    var form = sw.form || sw.closest("form");
    var flips = form ? Array.prototype.slice.call(form.querySelectorAll("[data-flip]")) : [];
    var before = flips.map(function (f) { return f.value; });
    var state = sw.querySelector(".toggle-state[data-on-text]");
    var text = state ? state.textContent : null;
    sw.setAttribute("aria-checked", on ? "true" : "false");
    flips.forEach(function (f) { f.value = nextValue(f.name, on); });
    if (state) state.textContent = on ? state.getAttribute("data-on-text") : state.getAttribute("data-off-text");
    undo.push(function () {
      sw.setAttribute("aria-checked", was ? "true" : "false");
      flips.forEach(function (f, i) { f.value = before[i]; });
      if (state) state.textContent = text;
    });
  }

  function groupForms(name, within) {
    return Array.prototype.filter.call((within || document).querySelectorAll("form[data-optimistic-group]"), function (f) {
      return f.getAttribute("data-optimistic-group") === name;
    });
  }

  // A skill's "every agent" switches show whether each agent switch is on.
  function settle(name, undo) {
    var forms = groupForms(name);
    var agents = forms.filter(function (f) { return !f.hasAttribute("data-optimistic-all"); }).map(switchOf).filter(Boolean);
    if (!agents.length) return;
    var all = agents.every(isOn);
    forms.forEach(function (f) {
      if (f.hasAttribute("data-optimistic-all")) setSwitch(switchOf(f), all, undo);
    });
  }

  // Every agent switch of skill `name` on or off; switches that can't change stay.
  function setAgents(name, on, undo, within) {
    groupForms(name, within).forEach(function (f) {
      var sw = switchOf(f);
      if (sw && !sw.disabled && !f.hasAttribute("data-optimistic-all")) setSwitch(sw, on, undo);
    });
    settle(name, undo);
  }

  // ------------------------------------------------------------ the queue

  function busy() {
    return Object.keys(queues).some(function (k) { return queues[k].busy || queues[k].items.length; });
  }

  function enqueue(form, data, undo) {
    var key = form.getAttribute("action") || location.pathname;
    var q = queues[key] || (queues[key] = { busy: false, items: [] });
    (form.getAttribute("data-refresh") || "").split(/\s+/).forEach(function (id) { if (id) touched[id] = true; });
    q.items.push({ form: form, data: data, undo: undo, key: key });
    form.setAttribute("aria-busy", "true");
    // Until every save, refresh and passkey prompt of this round is over.
    document.documentElement.setAttribute("data-saving", "");
    say("saving", "Saving…");
    pump(q);
  }

  function pump(q) {
    if (q.busy) return;
    var item = q.items.shift();
    if (!item) return idle();
    q.busy = true;
    post(item).then(function (done) {
      q.busy = false;
      if (!q.items.some(function (i) { return i.form === item.form; })) item.form.removeAttribute("aria-busy");
      if (done.go) {
        // The hub wants a page first (a confirmation): nothing changed yet.
        drop(q, item);
        go(done.go);
        return;
      }
      if (done.error) fail(q, item, done.error);
      else saved(item, done.json);
      pump(q);
    });
  }

  function post(item) {
    return fetch(item.key, {
      method: "POST",
      credentials: "same-origin",
      headers: { "Accept": "application/json" },
      body: new URLSearchParams(item.data)
    }).then(function (res) {
      var json = (res.headers.get("content-type") || "").indexOf("application/json") !== -1;
      if (!json) {
        if (res.ok) return { json: { ok: true } };
        return { error: res.status === 403 ? "Your session ended. Sign in again; nothing changed." : "That didn't save; nothing changed." };
      }
      return res.json().then(function (j) {
        if (!res.ok || j.error) return { error: j.error || "That didn't save; nothing changed." };
        if (j.ok !== true && j.next) return { go: j.next };
        return { json: j };
      });
    }, function () {
      return { error: "Couldn't reach the hub, so nothing changed." };
    });
  }

  function undoAll(list) {
    for (var i = list.length - 1; i >= 0; i--) list[i]();
  }

  // Puts back the failed change and every change queued behind it on the same form action.
  function drop(q, item) {
    var rest = q.items.splice(0);
    for (var i = rest.length - 1; i >= 0; i--) {
      undoAll(rest[i].undo);
      rest[i].form.removeAttribute("aria-busy");
    }
    undoAll(item.undo);
  }

  function note(form, message) {
    var n = form.querySelector("[data-error]");
    if (!n && message) {
      n = document.createElement("p");
      n.className = "marginalia warn-note";
      n.setAttribute("role", "alert");
      n.setAttribute("data-error", "");
      form.appendChild(n);
    }
    if (!n) return;
    n.hidden = !message;
    n.textContent = message || "";
  }

  function fail(q, item, message) {
    drop(q, item);
    round.failed = true;
    // The page shows what it did before the change, with the reason beside it: not read again.
    (item.form.getAttribute("data-refresh") || "").split(/\s+/).forEach(function (id) { if (id) round.kept[id] = true; });
    note(item.form, message);
    say("error", message);
  }

  function saved(item, j) {
    note(item.form, "");
    round.saved = true;
    if (j.sent) round.sent = true;
    if (j.needs_passkey || j.send) round.passkey = true;
    item.form.querySelectorAll("[data-saved-value]").forEach(function (f) {
      f.setAttribute("data-saved-value", f.type === "checkbox" ? String(f.checked) : f.value);
    });
    if (item.form.hasAttribute("data-follow-now") && j.next) go(j.next);
  }

  function idle() {
    // Nothing to read again on a page that is going away (a moved skill's old page is gone).
    if (busy() || leaving) return;
    var r = round;
    var ids = Object.keys(touched).filter(function (id) { return !r.kept[id]; });
    touched = {};
    round = fresh();
    var sending = null;
    // After a refusal the pill keeps the reason; anything saved waits for Send.
    if (r.failed) sending = null;
    else if (r.passkey) sending = askToSend();
    else if (r.sent) say("synced", "Synced to your machines");
    else if (r.saved) say("saved", "Saved");
    Promise.all([refresh(ids), sending]).then(function () {
      if (busy()) return;
      document.documentElement.removeAttribute("data-saving");
      waiters.splice(0).forEach(function (run) { run(); });
    });
  }

  // Saved, but the hub needs the owner's passkey to send it (sync is locked, or the change
  // isn't routine). One tap sends everything saved; closing the prompt keeps it saved.
  function askToSend() {
    var send = window.mixtapePasskeySend;
    var later = { label: "Send", run: askToSend };
    if (!send || !window.PublicKeyCredential) return say("passkey", "Saved · tap your passkey to send", null);
    var here = location.pathname + location.search + location.hash;
    say("saving", "Tap your passkey to send…");
    return send(here, here, "", null).then(function (done) {
      if (done.review) return go(done.review);
      say("synced", done.nothing ? (done.message || "Your machines have every saved change") : "Sent to your machines");
    }, function () {
      say("passkey", "Saved · tap your passkey to send", later);
    });
  }

  // Reads the touched parts of the page again from the hub, so counts, badges and the
  // switches agree with what was saved. Open drawers and focus stay where they were.
  function refresh(ids) {
    if (!ids.length) return null;
    return fetch(location.href, { credentials: "same-origin", headers: { "Accept": "text/html" } })
      .then(function (res) { return res.ok ? res.text() : null; })
      .then(function (html) {
        if (!html) return;
        if (busy()) { ids.forEach(function (id) { touched[id] = true; }); return; }
        var doc = new DOMParser().parseFromString(html, "text/html");
        ids.forEach(function (id) {
          var old = document.getElementById(id);
          var fresh = doc.getElementById(id);
          if (!old || !fresh) return;
          var oldDetails = [old].concat(Array.prototype.slice.call(old.querySelectorAll("details")));
          var freshDetails = [fresh].concat(Array.prototype.slice.call(fresh.querySelectorAll("details")));
          oldDetails.forEach(function (d, i) {
            if (d.tagName === "DETAILS" && freshDetails[i] && freshDetails[i].tagName === "DETAILS") freshDetails[i].open = d.open;
          });
          var active = document.activeElement;
          var label = active && old.contains(active) ? active.getAttribute("aria-label") : null;
          var node = document.importNode(fresh, true);
          node.querySelectorAll("[autofocus]").forEach(function (el) { el.removeAttribute("autofocus"); });
          old.replaceWith(node);
          if (label) {
            var again = Array.prototype.filter.call(node.querySelectorAll("[aria-label]"), function (el) {
              return el.getAttribute("aria-label") === label;
            })[0];
            if (again) again.focus({ preventScroll: true });
          }
          if (window.htmx && window.htmx.process) window.htmx.process(node);
        });
      })
      .catch(function () {});
  }

  // ------------------------------------------------------------ what changes at once

  document.addEventListener("submit", function (event) {
    var form = event.target;
    if (!form.matches || !form.matches("form[data-optimistic]") || form.dataset.plain) return;
    // Settings' own Save buttons post the plain way, as before, once the background saves
    // before them are in (so an older one can't land after it).
    if (form.getAttribute("data-optimistic") === "autosave") {
      if (!document.documentElement.hasAttribute("data-saving")) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      waiters.push(function () {
        leaving = true;
        form.submit();
      });
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
    var submitter = event.submitter || null;
    // What to post is read before the page changes.
    var data = new FormData(form);
    if (submitter && submitter.name) data.append(submitter.name, submitter.value);
    var undo = [];
    var sw = submitter && submitter.getAttribute("role") === "switch" ? submitter : null;
    if (!submitter && form.querySelectorAll('[role="switch"]').length === 1) sw = switchOf(form);
    var group = form.getAttribute("data-optimistic-group");
    var scope = form.getAttribute("data-optimistic-scope");
    if (sw) {
      var on = !isOn(sw);
      setSwitch(sw, on, undo);
      if (group && form.hasAttribute("data-optimistic-all")) setAgents(group, on, undo);
      else if (group) settle(group, undo);
    } else if (scope && submitter && (submitter.value === "on" || submitter.value === "off")) {
      var box = document.getElementById(scope);
      var names = {};
      if (box) box.querySelectorAll("form[data-optimistic-group]").forEach(function (f) { names[f.getAttribute("data-optimistic-group")] = true; });
      Object.keys(names).forEach(function (n) { setAgents(n, submitter.value === "on", undo, box); });
    }
    // "Use in…" closes once applied; a choice that moves the skill goes to its new page.
    var use = form.closest("details.use-in");
    if (use) use.open = false;
    if (form.hasAttribute("data-follow") || form.querySelector("[data-follow]:checked")) form.setAttribute("data-follow-now", "");
    else form.removeAttribute("data-follow-now");
    enqueue(form, data, undo);
  }, true);

  // Settings save as each switch or picker changes; their Save buttons still work.
  document.addEventListener("change", function (event) {
    var field = event.target;
    var form = field.form;
    if (!form || form.getAttribute("data-optimistic") !== "autosave" || form.dataset.plain) return;
    if (!field.matches("input[type=checkbox], input[type=radio], select")) return;
    // A refused save puts the field back to what the hub last saved.
    var undo = [function () {
      var last = field.getAttribute("data-saved-value");
      if (last === null) return;
      if (field.type === "checkbox") field.checked = last === "true";
      else field.value = last;
    }];
    enqueue(form, new FormData(form), undo);
  });

  function remember(root) {
    root.querySelectorAll('form[data-optimistic="autosave"]').forEach(function (form) {
      form.querySelectorAll("input[type=checkbox], select").forEach(function (f) {
        f.setAttribute("data-saved-value", f.type === "checkbox" ? String(f.checked) : f.value);
      });
    });
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", function () { remember(document); });
  else remember(document);

  // A form that really posts (no script took it over) leaves the page on purpose.
  document.addEventListener("submit", function (event) {
    if (!event.defaultPrevented) leaving = true;
  });

  // Leaving while a change is still on its way would lose it: the browser asks first.
  window.addEventListener("beforeunload", function (event) {
    if (leaving || !busy()) return;
    event.preventDefault();
    event.returnValue = "";
  });
})();
