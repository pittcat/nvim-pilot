(function () {
  "use strict";
  var dataEl = document.getElementById("trace-data");
  var raw = dataEl ? dataEl.textContent : "null";
  var trace = null;
  try { trace = JSON.parse(raw); } catch (err) { trace = null; }
  var app = document.getElementById("app");
  if (!app) { return; }
  function clear(node) { while (node.firstChild) node.removeChild(node.firstChild); }
  function el(name, className, text) {
    var node = document.createElement(name);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }
  function pretty(value) {
    if (value === undefined || value === null) return "";
    if (typeof value === "string") return value;
    try { return JSON.stringify(value, null, 2); } catch (err) { return String(value); }
  }
  function charWidth(cp) {
    if (cp === 0) return 0;
    if (cp < 32 || (cp >= 0x7f && cp < 0xa0)) return 0;
    if (cp >= 0x300 && cp <= 0x36f) return 0;
    if ((cp >= 0x1100 && cp <= 0x115f) || (cp >= 0x2e80 && cp <= 0xa4cf) ||
        (cp >= 0xac00 && cp <= 0xd7a3) || (cp >= 0xf900 && cp <= 0xfaff) ||
        (cp >= 0xfe10 && cp <= 0xfe6f) || (cp >= 0xff00 && cp <= 0xff60) ||
        (cp >= 0xffe0 && cp <= 0xffe6) || (cp >= 0x1f300 && cp <= 0x1faff) ||
        (cp >= 0x20000 && cp <= 0x3fffd)) return 2;
    return 1;
  }
  function glyphsFromFrame(frame) {
    var rows = [];
    if (frame && Array.isArray(frame.cells) && frame.cells.length) {
      var width = Number(frame.width || 0);
      for (var r = 0; r < frame.cells.length; r += width || frame.cells.length) {
        var row = [];
        for (var c = 0; c < width && r + c < frame.cells.length; c++) {
          var cell = frame.cells[r + c] || {};
          if (cell.continuation) { row.push({ text: "", width: 0, continuation: true }); continue; }
          var text = cell.text === undefined ? " " : String(cell.text);
          var w = 0;
          Array.from(text).forEach(function (ch) { w += charWidth(ch.codePointAt(0)); });
          if (w < 1) w = 1;
          row.push({ text: text, width: w, continuation: false });
        }
        rows.push(row);
      }
      return rows;
    }
    var lines = (frame && Array.isArray(frame.lines)) ? frame.lines : [];
    lines.forEach(function (line) {
      var row = [];
      Array.from(String(line)).forEach(function (ch) {
        var w = charWidth(ch.codePointAt(0));
        row.push({ text: ch, width: w > 0 ? w : 0, continuation: false });
      });
      rows.push(row);
    });
    return rows;
  }
  function frameSignature(frame) {
    if (!frame) return "";
    var rows = (frame.lines || []).join("\n");
    return [frame.width, frame.height, frame.mode || "", rows].join("|");
  }
  function renderGrid(frame, label) {
    var wrap = el("section", "frame-panel");
    wrap.appendChild(el("h3", "panel-title", label + (frame ? "" : " (missing)")));
    if (!frame) {
      wrap.appendChild(el("p", "gap", "Frame evidence is missing; this is a gap, not an empty screen."));
      return wrap;
    }
    if (frame.missing_reason) {
      wrap.appendChild(el("p", "gap", "Missing frame: " + frame.missing_reason));
    }
    var meta = el("div", "frame-meta");
    meta.textContent = (frame.width || "?") + "x" + (frame.height || "?") +
      " source=" + (frame.source || "unknown") +
      " seq=" + (frame.seq === undefined ? "?" : frame.seq) +
      " columns=" + (frame.columns_source || "unknown");
    wrap.appendChild(meta);
    var grid = el("div", "grid");
    var rows = glyphsFromFrame(frame);
    var cursor = frame.cursor && frame.cursor_available !== false ? frame.cursor : null;
    rows.forEach(function (row, rowIndex) {
      var line = el("div", "grid-row");
      line.setAttribute("role", "row");
      row.forEach(function (cell, colIndex) {
        var span = el("span", "grid-cell", cell.continuation ? "" : cell.text);
        span.style.width = (cell.width * 1) + "ch";
        if (cell.continuation) span.className += " continuation";
        line.appendChild(span);
      });
      var rowLine = frame.lines && frame.lines[rowIndex];
      if (rowLine === undefined && frame.raw_lines && frame.raw_lines[rowIndex] !== undefined) {
        rowLine = frame.raw_lines[rowIndex].replace(/\s+$/, "");
      }
      if (!row.length && rowLine) {
        line.textContent = rowLine;
      }
      if (cursor && cursor.row === rowIndex) {
        line.setAttribute("data-cursor-col", String(cursor.col));
      }
      grid.appendChild(line);
    });
    wrap.appendChild(grid);
    if (cursor) {
      wrap.appendChild(el("p", "cursor-note", "cursor row=" + cursor.row + " col=" + cursor.col));
    }
    return wrap;
  }
  function normalizeText(trace, checkpoint) {
    if (!trace || !Array.isArray(trace.events)) return null;
    for (var i = 0; i < trace.events.length; i++) {
      var ev = trace.events[i];
      if (checkpoint !== undefined && checkpoint !== null && String(ev.checkpoint || ev.step_id || "") === String(checkpoint)) {
        return ev;
      }
    }
    return null;
  }
  if (!trace || typeof trace !== "object") {
    app.appendChild(el("p", "gap", "Trace data is unavailable or invalid."));
    return;
  }
  var isCompare = trace.mode === "compare";
  var rootTrace = isCompare ? trace.left : trace;
  var events = Array.isArray(rootTrace.events) ? rootTrace.events.slice() : [];
  var query = "";
  var statusFilter = "all";
  var kindFilter = "all";
  var selected = 0;
  var currentHashStep = null;

  var header = el("header", "trace-header");
  var main = el("main", "trace-layout");
  var sidebar = el("aside", "trace-sidebar");
  var center = el("section", "trace-center");
  var details = el("aside", "trace-details");
  main.appendChild(sidebar);
  main.appendChild(center);
  main.appendChild(details);
  var manifest = rootTrace.manifest || {};
  var h1 = el("h1", "trace-title", "Nvim Pilot Trace " + (manifest.run_id || ""));
  header.appendChild(h1);
  var status = el("div", "trace-status");
  header.appendChild(status);
  app.appendChild(header);
  app.appendChild(main);

  function eventLabel(ev, index) {
    return "s" + String(ev.step_index !== undefined ? ev.step_index : index) + " " +
      (ev.kind || "step") + " [" + (ev.status || "unknown") + "]";
  }
  function eventFailures(list) {
    return list.filter(function (ev) { return ev.status === "failed" || ev.status === "timeout" || ev.status === "error"; });
  }
  function filteredEvents() {
    return events.filter(function (ev, index) {
      if (statusFilter !== "all" && ev.status !== statusFilter) return false;
      if (kindFilter !== "all" && ev.kind !== kindFilter) return false;
      if (query) {
        var haystack = [eventLabel(ev, index), pretty(ev.message || ""), pretty(ev.kind || ""), pretty(ev.status || "")].join(" ").toLowerCase();
        if (haystack.indexOf(query) === -1) return false;
      }
      return true;
    });
  }
  function findFirstFailure() {
    var failures = eventFailures(events);
    if (!failures.length) return events.length ? 0 : -1;
    return events.indexOf(failures[0]);
  }
  function parseHash() {
    var match = /(?:^|[#&])step=(\d+)/.exec(window.location.hash || "");
    return match ? Number(match[1]) : null;
  }
  function updateHash(index) {
    var ev = events[index];
    if (!ev) return;
    var step = ev.step_index !== undefined ? ev.step_index : index;
    currentHashStep = step;
    try { window.history.replaceState(null, "", "#step=" + step); }
    catch (err) { window.location.hash = "step=" + step; }
  }
  function frameFor(t, id) {
    if (!t || !t.frames || id === undefined || id === null) return null;
    return t.frames[String(id)] || null;
  }
  function renderEventList() {
    clear(sidebar);
    var toolbar = el("div", "toolbar");
    var search = el("input", "search");
    search.type = "search";
    search.placeholder = "Filter steps, text, status";
    search.value = query;
    search.addEventListener("input", function () { query = search.value.toLowerCase(); renderEventList(); });
    toolbar.appendChild(search);
    var statusSelect = el("select", "filter-status");
    ["all", "ok", "failed", "timeout", "error"].forEach(function (value) {
      var opt = el("option", "", value);
      opt.value = value;
      if (value === statusFilter) opt.selected = true;
      statusSelect.appendChild(opt);
    });
    statusSelect.addEventListener("change", function () { statusFilter = statusSelect.value; renderEventList(); });
    toolbar.appendChild(statusSelect);
    var kindSelect = el("select", "filter-kind");
    var kinds = {};
    events.forEach(function (ev) { if (ev.kind) kinds[ev.kind] = true; });
    var kindValues = ["all"].concat(Object.keys(kinds).sort());
    kindValues.forEach(function (value) {
      var opt = el("option", "", value);
      opt.value = value;
      if (value === kindFilter) opt.selected = true;
      kindSelect.appendChild(opt);
    });
    kindSelect.addEventListener("change", function () { kindFilter = kindSelect.value; renderEventList(); });
    toolbar.appendChild(kindSelect);
    var prev = el("button", "nav-btn", "Prev failure");
    prev.addEventListener("click", function () { gotoFailure(-1); });
    var next = el("button", "nav-btn", "Next failure");
    next.addEventListener("click", function () { gotoFailure(1); });
    toolbar.appendChild(prev);
    toolbar.appendChild(next);
    sidebar.appendChild(toolbar);
    if (isCompare) {
      var pairs = el("div", "compare-pairs");
      pairs.appendChild(el("h2", "", "Logical pairings"));
      (trace.pairs || []).forEach(function (pair) {
        var item = el("div", "pair-item", String(pair.checkpoint || "?") + " : " + String(pair.left_status || "?") + " -> " + String(pair.right_status || "?"));
        if (pair.ambiguous) item.className += " ambiguous";
        pairs.appendChild(item);
      });
      (trace.unmatched_left || []).slice(0, 20).forEach(function (item) {
        pairs.appendChild(el("div", "pair-item unmatched", "left unmatched: " + String(item.checkpoint || item.seq || item.index)));
      });
      (trace.unmatched_right || []).slice(0, 20).forEach(function (item) {
        pairs.appendChild(el("div", "pair-item unmatched", "right unmatched: " + String(item.checkpoint || item.seq || item.index)));
      });
      sidebar.appendChild(pairs);
    }
    var list = el("ol", "event-list");
    var filtered = filteredEvents();
    if (!filtered.length) {
      list.appendChild(el("li", "gap", "No events match the current filters."));
    }
    filtered.forEach(function (ev) {
      var index = events.indexOf(ev);
      var item = el("li", "event-item status-" + (ev.status || "unknown") + (index === selected ? " selected" : ""));
      var button = el("button", "event-button", eventLabel(ev, index));
      button.type = "button";
      button.addEventListener("click", function () { select(index, true); });
      item.appendChild(button);
      if (ev.duration_ms !== undefined) {
        item.appendChild(el("span", "event-duration", String(ev.duration_ms) + " ms"));
      }
      if (ev.status !== "ok") {
        item.appendChild(el("span", "event-message", String(ev.message || ev.status || "")));
      }
      list.appendChild(item);
    });
    sidebar.appendChild(list);
  }
  function gotoFailure(direction) {
    var failures = eventFailures(events);
    if (!failures.length) return;
    var currentIndex = selected;
    var next = null;
    if (direction > 0) {
      for (var i = 0; i < failures.length; i++) {
        var idx = events.indexOf(failures[i]);
        if (idx > currentIndex) { next = idx; break; }
      }
      if (next === null) next = events.indexOf(failures[0]);
    } else {
      for (var j = failures.length - 1; j >= 0; j--) {
        var prevIdx = events.indexOf(failures[j]);
        if (prevIdx < currentIndex) { next = prevIdx; break; }
      }
      if (next === null) next = events.indexOf(failures[failures.length - 1]);
    }
    select(next, true);
  }
  function renderFramePair(leftFrame, rightFrame, leftLabel, rightLabel) {
    var row = el("div", "frame-row");
    row.appendChild(renderGrid(leftFrame, leftLabel));
    row.appendChild(renderGrid(rightFrame, rightLabel));
    var diff = null;
    if (leftFrame && rightFrame) {
      var changed = frameSignature(leftFrame) !== frameSignature(rightFrame);
      diff = el("p", changed ? "diff-changed" : "diff-same", changed ? "Before and after frames differ" : "Before and after frames are identical");
    } else {
      diff = el("p", "gap", "Diff is unavailable because one frame is missing.");
    }
    return { row: row, diff: diff };
  }
  function renderDetails(index) {
    clear(center);
    clear(details);
    var ev = events[index];
    if (!ev) {
      center.appendChild(el("p", "gap", "No event selected."));
      return;
    }
    var heading = el("h2", "step-heading", eventLabel(ev, index));
    center.appendChild(heading);
    if (ev.message !== undefined && ev.message !== null) {
      center.appendChild(el("p", "step-message", pretty(ev.message)));
    }
    var t = rootTrace;
    var before = frameFor(t, ev.before);
    var after = frameFor(t, ev.after);
    if (isCompare) {
      var leftEvents = Array.isArray(trace.left.events) ? trace.left.events : [];
      var rightEvents = Array.isArray(trace.right.events) ? trace.right.events : [];
      var key = ev.checkpoint || ev.step_id;
      var rightEvent = normalizeText(trace.right, key);
      var rightBefore = rightEvent ? frameFor(trace.right, rightEvent.before) : null;
      var rightAfter = rightEvent ? frameFor(trace.right, rightEvent.after) : null;
      var pair = renderFramePair(before, rightBefore, "Left before", "Right before");
      center.appendChild(pair.row);
      center.appendChild(pair.diff);
      var pair2 = renderFramePair(after, rightAfter, "Left after", "Right after");
      center.appendChild(pair2.row);
      center.appendChild(pair2.diff);
      if (!rightEvent) {
        center.appendChild(el("p", "gap", "No unique logical match on the right side; frames are not paired."));
      }
      details.appendChild(el("h2", "", "Right event"));
      details.appendChild(el("pre", "json-view", pretty(rightEvent || { note: "unmatched" })));
      if (rightEvents.indexOf(rightEvent) < 0) {
        details.appendChild(el("p", "gap", "Unmatched event."));
      }
    } else {
      var frames = renderFramePair(before, after, "Before", "After");
      center.appendChild(frames.row);
      center.appendChild(frames.diff);
    }
    if (ev.missing_reason) {
      center.appendChild(el("p", "gap", "Missing evidence: " + String(ev.missing_reason)));
    }
    details.appendChild(el("h2", "", "Assertion / evidence"));
    var evidenceItems = Array.isArray(ev.evidence) ? ev.evidence : [];
    evidenceItems.forEach(function (id) {
      var evidence = (t.evidence || {})[String(id)] || (trace.left && trace.left.evidence && trace.left.evidence[String(id)]) || null;
      details.appendChild(el("h3", "", String(id)));
      details.appendChild(el("pre", "json-view", pretty(evidence)));
      if (evidence && evidence.source_location && evidence.source_location.verified) {
        var src = evidence.source_location;
        var line = el("p", "source-link", String(src.file || "") + ":" + String(src.line || ""));
        var copy = el("button", "copy-path", "Copy path");
        copy.type = "button";
        copy.addEventListener("click", function () {
          try { if (navigator.clipboard) navigator.clipboard.writeText(String(src.file || "") + ":" + String(src.line || "")); } catch (err) {}
        });
        details.appendChild(line);
        details.appendChild(copy);
        if (Array.isArray(src.snippet)) {
          details.appendChild(el("pre", "snippet", src.snippet.join("\n")));
        }
      }
    });
    if (ev.context) {
      details.appendChild(el("h2", "", "Failure context"));
      details.appendChild(el("pre", "json-view", pretty(ev.context)));
    }
    if (ev.missing_reason) {
      details.appendChild(el("h2", "", "Evidence gaps"));
      details.appendChild(el("p", "gap", String(ev.missing_reason)));
    }
    if (ev.context && Array.isArray(ev.context.event_gaps)) {
      details.appendChild(el("h2", "", "Event gaps"));
      details.appendChild(el("pre", "json-view", pretty(ev.context.event_gaps)));
    }
    if (Array.isArray(trace.gaps) && trace.gaps.length) {
      details.appendChild(el("h2", "", "Archive gaps"));
      details.appendChild(el("pre", "json-view", pretty(trace.gaps)));
    }
    var correlations = rootTrace.correlations && Array.isArray(rootTrace.correlations.records)
      ? rootTrace.correlations.records : [];
    if (correlations.length) {
      details.appendChild(el("h2", "", "Correlated managed iterations"));
      correlations.forEach(function (record) {
        if (!record || typeof record !== "object") return;
        var card = el("div", "correlation-item");
        var summary = "verdict=" + String(record.verdict || "unknown") +
          " target=" + String(record.target || "?") +
          " run=" + String(record.run_id === undefined ? "?" : record.run_id) +
          " generation=" + String(record.generation === undefined ? "?" : record.generation) +
          " revision=" + String(record.revision || "?");
        card.appendChild(el("p", "correlation-summary", summary));
        if (record.reason) {
          card.appendChild(el("p", "gap", "Reason: " + String(record.reason)));
        }
        if (record.frame_id) {
          var frameId = String(record.frame_id);
          var linkedFrame = frameFor(t, frameId);
          var button = el("button", "correlation-frame-btn",
            linkedFrame ? "Show linked frame " + frameId : "Linked frame missing: " + frameId);
          button.type = "button";
          button.addEventListener("click", function () {
            center.appendChild(renderGrid(linkedFrame, "Correlation frame " + frameId));
          });
          card.appendChild(button);
          if (!linkedFrame) {
            card.appendChild(el("p", "gap",
              "Correlation frame gap: " + frameId + " is not present in this archive."));
          }
        } else {
          card.appendChild(el("p", "gap",
            "No linked frame was recorded; explicit correlation gaps are shown below."));
        }
        if (Array.isArray(record.gaps) && record.gaps.length) {
          card.appendChild(el("pre", "json-view", pretty(record.gaps)));
        }
        details.appendChild(card);
      });
    }
    if (trace.trials) {
      details.appendChild(el("h2", "", "Reduction trials"));
      details.appendChild(el("pre", "json-view", pretty(trace.trials)));
    }
    if (trace.media) {
      details.appendChild(el("h2", "", "Media attachment"));
      details.appendChild(el("p", "media-note", String(trace.media.name || "") + " (" + String(trace.media.bytes || 0) + " bytes, sha256 " + String(trace.media.sha256 || "") + ") - sibling attachment, not loaded by this page"));
    }
  }
  function select(index, updateLocation) {
    if (index < 0 || index >= events.length) return;
    selected = index;
    if (updateLocation) updateHash(index);
    renderEventList();
    renderDetails(index);
  }
  var failures = eventFailures(events);
  var hashStep = parseHash();
  var initial = hashStep !== null ? events.findIndex(function (ev) { return Number(ev.step_index !== undefined ? ev.step_index : ev.step_id) === hashStep; }) : -1;
  if (initial < 0) initial = findFirstFailure();
  if (initial >= 0) selected = initial;
  var correlationRecords = rootTrace.correlations && Array.isArray(rootTrace.correlations.records)
    ? rootTrace.correlations.records.length : 0;
  status.textContent = "status: " + (failures.length ? failures.length + " failed/invalid step(s), first failure selected" : "no failed steps") +
    " | events: " + events.length + " | frames: " + Object.keys(rootTrace.frames || {}).length +
    " | correlations: " + correlationRecords +
    (rootTrace.partial || trace.partial || (Array.isArray(trace.gaps) && trace.gaps.length > 0)
      ? " | partial evidence: gaps are shown explicitly" : "");
  document.addEventListener("keydown", function (event) {
    if (event.target && (event.target.tagName === "INPUT" || event.target.tagName === "SELECT")) return;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") { event.preventDefault(); select(Math.min(events.length - 1, selected + 1), true); }
    if (event.key === "ArrowLeft" || event.key === "ArrowUp") { event.preventDefault(); select(Math.max(0, selected - 1), true); }
    if (event.key === "Home") { event.preventDefault(); select(0, true); }
    if (event.key === "End" && events.length) { event.preventDefault(); select(events.length - 1, true); }
    if (event.key === "f") { event.preventDefault(); gotoFailure(1); }
  });
  select(selected, false);
})();
