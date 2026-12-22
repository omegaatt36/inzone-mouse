// Paste into the DevTools console of INZONE Hub for web *before* clicking
// "connect". It wraps WebHID so every report the page sends or receives is
// recorded, then `inzoneLog.download()` saves it as JSON lines for
// `inzone capture <file> --diff`.
//
// Mark what you are about to do with `inzoneLog.mark("dpi 800 -> 1600")`;
// the note is attached to the next entry.
(() => {
  const entries = [];
  const t0 = performance.now();
  let pendingLabel = null;
  const hex = (view) =>
    Array.from(new Uint8Array(view.buffer, view.byteOffset, view.byteLength))
      .map((b) => b.toString(16).padStart(2, "0"))
      .join(" ");
  const push = (op, reportId, data) => {
    const e = { t: +(performance.now() - t0).toFixed(1), op, reportId, data: hex(data) };
    if (pendingLabel) {
      e.label = pendingLabel;
      pendingLabel = null;
    }
    entries.push(e);
  };
  const toView = (d) => (ArrayBuffer.isView(d) ? d : new Uint8Array(d));

  const proto = HIDDevice.prototype;
  const origSend = proto.sendReport;
  const origSendFeature = proto.sendFeatureReport;
  const origRecvFeature = proto.receiveFeatureReport;
  const origOpen = proto.open;

  proto.sendReport = function (id, data) {
    push("sendReport", id, toView(data));
    return origSend.call(this, id, data);
  };
  proto.sendFeatureReport = function (id, data) {
    push("sendFeatureReport", id, toView(data));
    return origSendFeature.call(this, id, data);
  };
  proto.receiveFeatureReport = async function (id) {
    const view = await origRecvFeature.call(this, id);
    push("receiveFeatureReport", id, view);
    return view;
  };
  proto.open = async function () {
    if (!this.__inzoneLogged) {
      this.__inzoneLogged = true;
      this.addEventListener("inputreport", (ev) => push("inputReport", ev.reportId, ev.data));
    }
    return origOpen.call(this);
  };

  window.inzoneLog = {
    entries,
    mark(label) {
      pendingLabel = label;
    },
    download(name = "inzone-capture.jsonl") {
      const blob = new Blob([entries.map((e) => JSON.stringify(e)).join("\n") + "\n"], {
        type: "application/x-ndjson",
      });
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = name;
      a.click();
      URL.revokeObjectURL(a.href);
    },
  };
  console.log("inzoneLog ready: connect the mouse, then inzoneLog.download()");
})();
