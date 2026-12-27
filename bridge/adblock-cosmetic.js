// Sodium adblock cosmetic layer (Dev 0.24.0).
//
// This script is injected at document start into service and
// link-popup documents. It has two jobs:
//
// 1. Report new CSS classes and ids to Rust in small batches.
//    Rust asks the shared Brave adblock-rust engine which generic
//    hide selectors apply to this page and sends only those
//    selectors back through __sodiumAdblockGeneric.
// 2. Apply the URL-specific payload Rust registered for this
//    document: hide selectors, procedural actions, and the
//    scriptlet code produced by adblock-rust from the pinned
//    resource bundle. Filter-list text never becomes code here;
//    scriptlets come only from that pinned bundle.
//
// The page is untrusted. Reports are capped here and revalidated
// in Rust. Rust calls __sodiumAdblockSetEnabled whenever the
// global switch, the pause, or this service's exemption changes
// (Patch 1): turning the blocker off removes the style element
// and stops procedural work and generic reporting at once, and
// Rust cancels the registered document scripts so a reload runs
// no cosmetic payload or scriptlet either. Turning it back on
// restores the hide selectors collected so far and rescans for
// generic reporting. Scriptlets that already ran in this
// document cannot be undone until the service is reloaded,
// which the UI states.
(function () {
  "use strict";
  if (window.__sodiumAdblockCosmetic) return;
  window.__sodiumAdblockCosmetic = true;

  var enabled = window.__sodiumAdblockEnabledAtStart !== false;
  var genericDisabled = false;
  var styleEl = null;
  var appliedSelectors = Object.create(null);
  var selectorList = [];
  var proceduralRules = [];
  var proceduralTimer = 0;
  var seenClasses = Object.create(null);
  var seenIds = Object.create(null);
  var pendingClasses = [];
  var pendingIds = [];
  var reportTimer = 0;

  function host() {
    try {
      return window.chrome && window.chrome.webview ? window.chrome.webview : null;
    } catch (e) {
      return null;
    }
  }

  function ensureStyle() {
    if (styleEl && styleEl.isConnected) return styleEl;
    styleEl = document.createElement("style");
    styleEl.setAttribute("data-sodium-adblock", "1");
    var root = document.head || document.documentElement;
    if (root) root.appendChild(styleEl);
    return styleEl;
  }

  function insertRules(selectors) {
    var sheet = ensureStyle().sheet;
    if (!sheet) return;
    // Insert one rule at a time: one selector this WebView2
    // build cannot parse must not drop every other hide rule.
    for (var j = 0; j < selectors.length; j++) {
      try {
        sheet.insertRule(selectors[j] + " { display: none !important; }", sheet.cssRules.length);
      } catch (e) { /* unsupported selector: skip only this rule */ }
    }
  }

  function addSelectors(selectors) {
    if (!enabled || !Array.isArray(selectors)) return;
    var fresh = [];
    for (var i = 0; i < selectors.length; i++) {
      var selector = String(selectors[i] || "");
      if (!selector || selector.length > 2000 || appliedSelectors[selector]) continue;
      appliedSelectors[selector] = true;
      selectorList.push(selector);
      fresh.push(selector);
    }
    if (fresh.length) insertRules(fresh);
  }

  function parseRegexArg(arg) {
    var text = String(arg || "");
    if (text.length >= 2 && text.charAt(0) === "/") {
      var last = text.lastIndexOf("/");
      if (last > 0) {
        try { return new RegExp(text.slice(1, last), text.slice(last + 1)); } catch (e) { return null; }
      }
    }
    return null;
  }

  function textMatches(value, arg) {
    var regex = parseRegexArg(arg);
    if (regex) return regex.test(value);
    return value.indexOf(String(arg || "")) !== -1;
  }

  function matchesAttr(el, arg) {
    // uBlock form: [name] or [name="value"] / [name=/regex/].
    var match = /^\[\s*([^\s\]~|^$*=\/]+)\s*(?:([~|^$*]?=)\s*(.+?))?\s*\]$/.exec(String(arg || ""));
    if (!match) return false;
    var value = el.getAttribute ? el.getAttribute(match[1]) : null;
    if (value === null) return false;
    if (!match[2]) return true;
    var wanted = String(match[3] || "").trim();
    if ((wanted.charAt(0) === '"' && wanted.charAt(wanted.length - 1) === '"') ||
        (wanted.charAt(0) === "'" && wanted.charAt(wanted.length - 1) === "'")) {
      wanted = wanted.slice(1, -1);
    }
    var regex = parseRegexArg(wanted);
    if (regex) return regex.test(value);
    if (match[2] === "=") return value === wanted;
    if (match[2] === "*=") return value.indexOf(wanted) !== -1;
    if (match[2] === "^=") return value.indexOf(wanted) === 0;
    if (match[2] === "$=") return value.slice(-wanted.length) === wanted;
    if (match[2] === "~=") return (" " + value + " ").indexOf(" " + wanted + " ") !== -1;
    if (match[2] === "|=") return value === wanted || value.indexOf(wanted + "-") === 0;
    return false;
  }

  function matchesCss(el, arg, pseudo) {
    var text = String(arg || "");
    var colon = text.indexOf(":");
    if (colon <= 0) return false;
    var property = text.slice(0, colon).trim();
    var wanted = text.slice(colon + 1).trim();
    var value = "";
    try {
      value = window.getComputedStyle(el, pseudo || null).getPropertyValue(property) || "";
    } catch (e) { return false; }
    var regex = parseRegexArg(wanted);
    if (regex) return regex.test(value);
    return value.trim() === wanted.replace(/^['"]|['"]$/g, "");
  }

  function applyOperator(elements, operator) {
    if (!operator || typeof operator !== "object") return [];
    var type = operator.type;
    var arg = operator.arg;
    var out = [];
    var i;
    var el;
    if (type === "css-selector") {
      for (i = 0; i < elements.length; i++) {
        el = elements[i];
        try {
          if (el === document) {
            out.push.apply(out, Array.prototype.slice.call(document.querySelectorAll(arg)));
          } else if (el.querySelectorAll) {
            if (el.matches && el.matches(arg)) out.push(el);
            out.push.apply(out, Array.prototype.slice.call(el.querySelectorAll(arg)));
          }
        } catch (e) { /* invalid selector for this engine */ }
      }
      return out;
    }
    if (type === "xpath") {
      for (i = 0; i < elements.length; i++) {
        try {
          var result = document.evaluate(String(arg || ""), elements[i] === document ? document : elements[i], null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
          for (var k = 0; k < result.snapshotLength; k++) {
            var node = result.snapshotItem(k);
            if (node && node.nodeType === 1) out.push(node);
          }
        } catch (e) { /* unsupported xpath */ }
      }
      return out;
    }
    for (i = 0; i < elements.length; i++) {
      el = elements[i];
      if (!el || el === document || el.nodeType !== 1) continue;
      var keep = false;
      try {
        if (type === "has-text") keep = textMatches(el.textContent || "", arg);
        else if (type === "matches-attr") keep = matchesAttr(el, arg);
        else if (type === "matches-css") keep = matchesCss(el, arg, null);
        else if (type === "matches-css-before") keep = matchesCss(el, arg, "::before");
        else if (type === "matches-css-after") keep = matchesCss(el, arg, "::after");
        else if (type === "matches-path") keep = textMatches(location.pathname + location.search, arg);
        else if (type === "min-text-length") keep = (el.textContent || "").trim().length >= Number(arg || 0);
        else if (type === "upward") {
          var steps = Number(arg);
          if (Number.isFinite(steps) && String(arg).trim() !== "") {
            var node = el;
            for (var s = 0; s < steps && node; s++) node = node.parentElement;
            if (node) out.push(node);
          } else if (el.closest) {
            var found = el.closest(String(arg || ""));
            if (found) out.push(found);
          }
          continue;
        }
      } catch (e) { keep = false; }
      if (keep) out.push(el);
    }
    return out;
  }

  function applyAction(elements, action) {
    for (var i = 0; i < elements.length; i++) {
      var el = elements[i];
      if (!el || el.nodeType !== 1) continue;
      try {
        if (!action) {
          el.style.setProperty("display", "none", "important");
        } else if (action.type === "remove") {
          el.remove();
        } else if (action.type === "style") {
          el.style.cssText += ";" + String(action.arg || "");
        } else if (action.type === "remove-attr") {
          el.removeAttribute(String(action.arg || ""));
        } else if (action.type === "remove-class") {
          el.classList.remove(String(action.arg || ""));
        }
      } catch (e) { /* one broken element must not stop the rest */ }
    }
  }

  function runProcedural() {
    proceduralTimer = 0;
    if (!enabled || !document.documentElement) return;
    for (var i = 0; i < proceduralRules.length; i++) {
      var rule = proceduralRules[i];
      if (!rule || !Array.isArray(rule.selector)) continue;
      var elements = [document];
      for (var j = 0; j < rule.selector.length && elements.length; j++) {
        elements = applyOperator(elements, rule.selector[j]);
        if (elements.length > 500) elements = elements.slice(0, 500);
      }
      applyAction(elements, rule.action || null);
    }
  }

  function scheduleProcedural() {
    if (proceduralTimer || !proceduralRules.length) return;
    proceduralTimer = window.setTimeout(runProcedural, 250);
  }

  window.__sodiumAdblockApply = function (payload) {
    if (!enabled || !payload) return;
    addSelectors(payload.hideSelectors || []);
    if (Array.isArray(payload.proceduralActions)) {
      for (var i = 0; i < payload.proceduralActions.length; i++) {
        try {
          var rule = typeof payload.proceduralActions[i] === "string"
            ? JSON.parse(payload.proceduralActions[i])
            : payload.proceduralActions[i];
          if (rule && proceduralRules.length < 500) proceduralRules.push(rule);
        } catch (e) { /* malformed procedural rule */ }
      }
      scheduleProcedural();
    }
    if (payload.csp) {
      try {
        var meta = document.createElement("meta");
        meta.setAttribute("http-equiv", "Content-Security-Policy");
        meta.setAttribute("content", String(payload.csp));
        (document.head || document.documentElement).appendChild(meta);
      } catch (e) { /* CSP meta is best effort at document start */ }
    }
  };

  window.__sodiumAdblockGeneric = function (selectors, generichide) {
    if (generichide) genericDisabled = true;
    addSelectors(selectors || []);
  };

  window.__sodiumAdblockSetEnabled = function (next) {
    var was = enabled;
    enabled = next !== false;
    if (enabled === was) return;
    if (!enabled) {
      // Stop now, not at the next navigation: drop the hide
      // style, cancel pending procedural work, and drop queued
      // generic reports. The selector list and procedural
      // rules are kept so switching back on restores them
      // without a reload.
      if (styleEl) {
        styleEl.remove();
        styleEl = null;
      }
      if (proceduralTimer) {
        window.clearTimeout(proceduralTimer);
        proceduralTimer = 0;
      }
      pendingClasses = [];
      pendingIds = [];
      return;
    }
    if (selectorList.length) insertRules(selectorList);
    // Names seen while disabled were dropped, so forget the
    // seen sets and rescan: generic reporting starts fresh.
    seenClasses = Object.create(null);
    seenIds = Object.create(null);
    if (document.documentElement) scan(document.documentElement);
    scheduleProcedural();
  };

  function queueName(list, seen, name) {
    name = String(name || "");
    if (!name || name.length > 128 || seen[name]) return;
    seen[name] = true;
    if (list.length < 300) list.push(name);
  }

  function collectFrom(node) {
    if (!node || node.nodeType !== 1) return;
    if (node.id) queueName(pendingIds, seenIds, node.id);
    if (node.classList) {
      for (var i = 0; i < node.classList.length; i++) {
        queueName(pendingClasses, seenClasses, node.classList[i]);
      }
    }
  }

  function flushReport() {
    reportTimer = 0;
    if (!enabled || genericDisabled) {
      pendingClasses = [];
      pendingIds = [];
      return;
    }
    if (!pendingClasses.length && !pendingIds.length) return;
    var h = host();
    if (!h) return;
    // The bridge caps messages at 8 KB in Rust. Send bounded
    // chunks and keep the remainder for the next flush.
    var classes = pendingClasses.splice(0, 80);
    var ids = pendingIds.splice(0, 40);
    try {
      h.postMessage(JSON.stringify({
        v: 1,
        t: "adblock-cosmetic",
        url: String(location.href || "").slice(0, 2048),
        classes: classes,
        ids: ids
      }));
    } catch (e) { /* host gone mid-navigation */ }
    if (pendingClasses.length || pendingIds.length) scheduleReport();
  }

  function scheduleReport() {
    if (reportTimer) return;
    reportTimer = window.setTimeout(flushReport, 200);
  }

  function scan(root) {
    if (!root) return;
    collectFrom(root);
    if (root.querySelectorAll) {
      var nodes = root.querySelectorAll("[class], [id]");
      var limit = Math.min(nodes.length, 3000);
      for (var i = 0; i < limit; i++) collectFrom(nodes[i]);
    }
    scheduleReport();
  }

  function startObserver() {
    if (!document.documentElement) return;
    scan(document.documentElement);
    scheduleProcedural();
    try {
      // Debounce mutasi: halaman sibuk dapat memicu ribuan
      // mutasi per detik. Akar dikumpulkan dulu, diproses
      // berkelompok tiap 150 ms dengan batas akar per kelompok,
      // supaya observer tidak berebut thread utama halaman.
      var pendingRoots = [];
      var mutationTimer = null;
      function flushMutations() {
        mutationTimer = null;
        var roots = pendingRoots.splice(0, 40);
        for (var i = 0; i < roots.length; i++) scan(roots[i]);
        if (pendingRoots.length) {
          mutationTimer = window.setTimeout(flushMutations, 150);
        }
        scheduleReport();
        scheduleProcedural();
      }
      var observer = new MutationObserver(function (mutations) {
        for (var i = 0; i < mutations.length; i++) {
          var mutation = mutations[i];
          if (mutation.type === "attributes") collectFrom(mutation.target);
          for (var j = 0; j < mutation.addedNodes.length; j++) {
            if (pendingRoots.length < 400) pendingRoots.push(mutation.addedNodes[j]);
          }
        }
        if (!mutationTimer) mutationTimer = window.setTimeout(flushMutations, 150);
      });
      observer.observe(document.documentElement, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["class", "id"]
      });
    } catch (e) { /* initial scan still ran */ }
  }

  if (document.documentElement) startObserver();
  else document.addEventListener("DOMContentLoaded", startObserver);
  document.addEventListener("DOMContentLoaded", function () {
    if (document.documentElement) scan(document.documentElement);
    scheduleProcedural();
  });
})();
