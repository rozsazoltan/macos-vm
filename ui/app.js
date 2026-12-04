const S = {
  settings: { vm_root: "", runtime: "", animations: true },
  onboarded: false,
  default_vm_root: "",
  runtimes: [],
  versions: [],
  vms: [],
  tabs: [],
  active: null,
  view: "home",
  settingsTab: "General",
  onboardStep: 0,
  draftRoot: "",
  draftRuntime: "",
  marketQuery: "",
  modal: null,
  install: null,
  installPoll: null,
  livePoll: null,
  livePollBusy: false,
  outputs: {},
  consoleFollow: {},
  starting: {},
};

const esc = (value) =>
  String(value ?? "").replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch]));

const icon = {
  close: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18"/></svg>',
  gear: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h10M18 7h2M4 17h2M10 17h10M8 5v4M16 15v4"/></svg>',
};

async function api(url, body) {
  const options = body === undefined ? {} : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
  const response = await fetch(url, options);
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data.error || response.statusText || "request failed");
  return data;
}

function toast(message, error = false) {
  const host = document.getElementById("toasts");
  const node = document.createElement("div");
  node.className = `toast${error ? " error" : ""}`;
  node.textContent = message;
  host.append(node);
  setTimeout(() => node.remove(), error ? 8000 : 4000);
}

function vmFor(path) {
  return S.vms.find((vm) => vm.config === path);
}

function activeVm() {
  return S.active ? vmFor(S.active) : null;
}

function statusClass(vm) {
  if (!vm) return "stopped";
  if (S.starting[vm.config]) return "busy";
  if (vm.status === "failed") return "failed";
  if (vm.status === "starting" || vm.status === "stopping") return "busy";
  if (vm.running) return "running";
  return "stopped";
}

function initial(name) {
  return (name || "?").trim().charAt(0).toUpperCase() || "?";
}

function output(path, key, value) {
  S.outputs[path] ||= {};
  if (value !== undefined) S.outputs[path][key] = value;
  return S.outputs[path][key] || "";
}

async function load() {
  const data = await api("/api/state");
  S.settings = data.settings || S.settings;
  S.onboarded = Boolean(data.onboarded);
  S.default_vm_root = data.default_vm_root || "";
  S.runtimes = data.runtimes || [];
  S.versions = data.versions || [];
  S.vms = data.vms || [];
  S.tabs = S.tabs.filter((path) => S.vms.some((vm) => vm.config === path));
  if (S.active && !S.tabs.includes(S.active)) S.active = S.tabs[0] || null;
  if (!S.onboarded) {
    S.view = "onboarding";
    if (!S.draftRoot) S.draftRoot = S.settings.vm_root || S.default_vm_root;
    if (!S.draftRuntime) S.draftRuntime = S.settings.runtime || S.runtimes[0] || "";
  } else if (S.view === "onboarding") {
    S.view = "home";
  }
  if (S.view === "vm" && !activeVm()) S.view = "home";
  render();
}

function render() {
  document.body.classList.toggle("onboarding", !S.onboarded);
  document.body.classList.toggle("no-animation", !S.settings.animations);
  renderChrome();
  renderView();
  renderModal();
}

function renderChrome() {
  const tabs = document.getElementById("tabs");
  tabs.innerHTML = S.tabs
    .map((path) => {
      const vm = vmFor(path);
      const active = S.view === "vm" && S.active === path;
      const cls = statusClass(vm);
      return `<button class="tab${active ? " active" : ""}" role="tab" aria-selected="${active}" data-action="open-tab" data-path="${esc(path)}" title="${esc(vm?.name || path)}">
        <span class="badge small">${esc(initial(vm?.name))}</span>
        <span class="tab-name">${esc(vm?.name || "VM")}</span>
        <span class="dot ${cls}"></span>
        <span class="tab-close" role="button" aria-label="Close tab" title="Close tab; the VM keeps running" data-action="close-tab" data-path="${esc(path)}">${icon.close}</span>
      </button>`;
    })
    .join("");
}

function renderView() {
  const view = document.getElementById("view");
  if (!S.onboarded) {
    view.innerHTML = onboardingView();
    return;
  }
  if (S.view === "market") view.innerHTML = marketplaceView();
  else if (S.view === "settings") view.innerHTML = settingsView();
  else if (S.view === "vm" && activeVm()) view.innerHTML = vmView(activeVm());
  else view.innerHTML = homeView();
  if (S.view === "market") bindMarketSearch();
}

function homeView() {
  const rows = S.vms
    .map(
      (vm) => `<button class="landing-row" data-vm-config="${esc(vm.config)}" data-action="${vm.configured === false ? "register-vm" : "open-tab"}" data-path="${esc(vm.configured === false ? vm.directory : vm.config)}" title="${esc(vm.directory)}">
         <span class="badge small">${esc(initial(vm.name))}</span>
         <span>${esc(vm.name)}</span>
         <small>${vm.configured === false ? "Needs setup" : vm.running ? "running" : "stopped"}</small>
       </button>`,
    )
    .join("");
  return `<section class="empty-state">
    <div class="empty-mark" aria-hidden="true">macos-vm</div>
    <h1>Run macOS on Windows.</h1>
    <p>Keep every guest in its own folder, open it in a tab, or inject a project and run its tests over SSH.</p>
    <div class="actions">
      <button class="button primary" data-action="new-tab">New VM</button>
      <button class="button" data-action="open-market">Browse marketplace</button>
    </div>
    <div class="landing-list">
      ${rows || '<div class="landing-empty">No VMs installed yet.</div>'}
      <button class="landing-row landing-marketplace" data-action="open-market">Install a macOS version</button>
    </div>
  </section>`;
}

function onboardingView() {
  const step = S.onboardStep;
  if (step === 0) {
    return `<section class="onboarding">
      <div class="empty-mark" aria-hidden="true">macos-vm</div>
      <span class="step">1 / 3</span>
      <h1>A desktop workspace for macOS VMs</h1>
      <p>Each VM lives in one folder. Run it in a tab, keep snapshots of its settings, and run project tests inside the guest over SSH.</p>
      <div class="actions"><button class="button primary" data-action="wizard-next">Next</button></div>
    </section>`;
  }
  if (step === 1) {
    return `<section class="onboarding">
      <div class="empty-mark" aria-hidden="true">macos-vm</div>
      <span class="step">2 / 3</span>
      <h1>Where should the VMs live?</h1>
      <p>Every installed macOS version gets its own folder under this root. You can change it later in Settings.</p>
      <div class="fields"><label class="field full">VM folder
        <input id="wizard-root" value="${esc(S.draftRoot || S.default_vm_root)}" spellcheck="false" placeholder="D:\\VMs">
        <small>Absolute path. Existing VMs keep their current location.</small>
      </label></div>
      <div class="actions"><button class="button" data-action="wizard-back">Back</button><button class="button primary" data-action="wizard-next">Next</button></div>
    </section>`;
  }
  const detected = S.runtimes.length
    ? `<div class="detected">${S.runtimes.map((path) => `<button data-action="use-runtime" data-path="${esc(path)}" title="${esc(path)}">${esc(path)}</button>`).join("")}</div>`
    : `<p class="muted">No runtime found automatically. Point to the folder that contains qemu-system-x86_64.exe and reims-util.exe.</p>`;
  return `<section class="onboarding">
    <div class="empty-mark" aria-hidden="true">macos-vm</div>
    <span class="step">3 / 3</span>
    <h1>Point to the Weims runtime</h1>
      <p>The runtime supplies QEMU, the graphics device and reims-util. It is stored once at the VM root in <code>.runtime</code> and shared by VMs.</p>
    <div class="fields"><label class="field full">Runtime folder
      <input id="wizard-runtime" value="${esc(S.draftRuntime)}" spellcheck="false" placeholder="C:\\Users\\you\\AppData\\Local\\Weims\\Manager\\runtimes\\...">
    </label></div>
    ${detected}
    <div class="actions"><button class="button" data-action="wizard-back">Back</button><button class="button primary" data-action="wizard-finish">Finish</button></div>
  </section>`;
}

function vmView(vm) {
  const cls = statusClass(vm);
  const starting = Boolean(S.starting[vm.config]);
  const status = starting ? "starting" : vm.status || (vm.running ? "running" : "stopped");
  const stopping = !starting && (status === "stopping" || status === "shutdown");
  const test = output(vm.config, "test");
  const log = output(vm.config, "console");
  return `<div class="page">
    <header class="vm-head">
      <div>
        <span class="eyebrow">VIRTUAL MACHINE</span>
        <h1>${esc(vm.name)}</h1>
        <div class="path" title="${esc(vm.directory)}">${esc(vm.directory)}</div>
      </div>
      <div class="actions">
        <span class="status ${cls}" data-vm-status><i></i>${esc(status)}</span>
        ${starting ? `<button class="button" data-vm-action data-state="starting" disabled>Starting...</button>` : stopping ? `<button class="button" data-vm-action data-state="stopping" disabled>Stopping...</button>` : vm.running ? `<button class="button" data-action="stop-vm" data-vm-action data-state="stop" data-path="${esc(vm.config)}">Stop</button>` : `<button class="button primary" data-action="start-vm" data-vm-action data-state="start" data-path="${esc(vm.config)}">Start</button>`}
        <button class="button" data-action="vm-settings" data-path="${esc(vm.config)}">Settings</button>
      </div>
    </header>
    <div class="vm-grid">
      <section class="panel">
        <div class="panel-head"><h2>Machine</h2><span class="muted mono">${esc(vm.resolution)}</span></div>
        <dl class="kv">
          <dt>CPU</dt><dd>${vm.cpus} vCPU</dd>
          <dt>Memory</dt><dd>${Math.round(vm.memory_mib / 1024)} GiB</dd>
          <dt>SSH</dt><dd>127.0.0.1:${vm.ssh_port}</dd>
          <dt>Folder</dt><dd title="${esc(vm.directory)}">${esc(vm.directory)}</dd>
        </dl>
        <p class="muted">The guest window opens separately. Closing this tab leaves the VM running.</p>
      </section>
      <section class="panel">
        <div class="panel-head"><h2>Run tests in the guest</h2></div>
        <label class="field">Project folder
          <input id="test-project" value="${esc(output(vm.config, "project"))}" placeholder="D:\\work\\my-project" spellcheck="false">
        </label>
        <label class="field">Command
          <input id="test-command" value="${esc(output(vm.config, "command") || "npm test")}" spellcheck="false">
        </label>
        <div class="actions"><button class="button primary" data-action="run-test" data-path="${esc(vm.config)}">Inject and run</button></div>
        <pre class="output" id="test-output">${esc(test || "No run yet.")}</pre>
      </section>
      <section class="panel wide">
        <div class="panel-head"><h2>Console</h2><div class="actions"><button class="button small" data-action="refresh-log" data-path="${esc(vm.config)}">Refresh</button></div></div>
        <div class="console-wrap">
          <pre class="output tall" id="console">${esc(log || "No log yet.")}</pre>
          <button class="jump-latest" data-action="jump-latest" hidden>Jump to latest</button>
        </div>
      </section>
    </div>
  </div>`;
}

function marketplaceView() {
  const missing = !S.settings.runtime;
  return `<div class="page">
    <button class="back-button" data-action="home">← back to homepage</button>
    <div class="market-head">
      <div><span class="eyebrow">MARKETPLACE</span><h1>Install macOS</h1><p>Online recovery installers. macOS downloads its latest release during setup.</p></div>
      <div class="market-tools">
        <input class="search" id="market-search" value="${esc(S.marketQuery)}" placeholder="Search versions..." aria-label="Search macOS versions">
      </div>
    </div>
    ${missing ? `<div class="notice warn">Set a runtime folder in Settings before installing. <button class="button small" data-action="open-settings">Open settings</button></div>` : ""}
    <div class="market-grid" id="market-grid">${marketCards()}</div>
  </div>`;
}

function marketCards() {
  const query = S.marketQuery.trim().toLowerCase();
  const versions = S.versions.filter((version) =>
    `${version.name} ${version.slug} ${version.number}`.toLowerCase().includes(query),
  );
  if (!versions.length) return `<div class="market-empty">No versions match your search.</div>`;
  return versions
    .map((version) => {
      const disabled = !S.settings.runtime;
      return `<article class="market-card">
        <div class="market-card-head">
          <span class="badge">${esc(initial(version.name))}</span>
          <div><h2>macOS ${esc(version.name)}</h2><code>${esc(version.slug)} · ${esc(version.number)}</code></div>
        </div>
        <p class="market-description">Online installer for Intel Macs${version.tested ? ", verified to the recovery menu." : "."}</p>
        <div class="market-meta">
          <span>64 GB+ disk</span>
          <span>SSH</span>
          ${version.tested ? '<span class="tested">tested</span>' : ""}
        </div>
        <div class="market-actions">
          <button class="button primary" data-action="install-version" data-slug="${esc(version.slug)}" ${disabled ? `disabled title="Set a runtime folder first"` : ""}>Install</button>
        </div>
      </article>`;
    })
    .join("");
}

function bindMarketSearch() {
  const search = document.getElementById("market-search");
  if (!search) return;
  search.addEventListener("input", (event) => {
    S.marketQuery = event.currentTarget.value;
    document.getElementById("market-grid").innerHTML = marketCards();
  });
}

function settingsView() {
  const tab = S.settingsTab;
  const tabs = ["General", "VM", "About"]
    .map((name) => `<button class="settings-tab${tab === name ? " active" : ""}" data-action="settings-tab" data-tab="${name}" role="tab" aria-selected="${tab === name}">${name}</button>`)
    .join("");
  let body = "";
  if (tab === "General") {
    const detected = S.runtimes.length
      ? `<div class="detected">${S.runtimes.map((path) => `<button data-action="use-runtime" data-path="${esc(path)}" title="${esc(path)}">${esc(path)}</button>`).join("")}</div>`
      : "";
    body = `<section class="settings-content">
      <div class="setting-row"><div><h2>VM folder</h2><p>Installed VMs and their disks live under this folder.</p><input id="settings-root" value="${esc(S.settings.vm_root)}" spellcheck="false"></div></div>
      <div class="setting-row"><div><h2>Runtime folder</h2><p>QEMU, the graphics device and reims-util. Detected automatically when possible.</p><div class="field-row"><input id="settings-runtime" value="${esc(S.settings.runtime)}" spellcheck="false"><button class="button" data-action="detect-runtime">Detect</button></div>${detected}</div></div>
      <div class="setting-row"><div><h2>Wordmark animation</h2><p>Turn the slow sheen off for a quieter window.</p></div><label class="preference-toggle"><input id="settings-animations" type="checkbox" ${S.settings.animations ? "checked" : ""}><span><b>Animate</b></span></label></div>
      <div class="actions"><button class="button primary" data-action="save-global">Save</button></div>
    </section>`;
  } else if (tab === "VM") {
    const vm = activeVm();
    body = vm
      ? `<section class="settings-content">
        <div class="setting-row"><div><h2>${esc(vm.name)}</h2><p class="mono">${esc(vm.directory)}</p></div><span class="status ${statusClass(vm)}"><i></i>${vm.running ? "running" : "stopped"}</span></div>
        <div class="fields">
          <label class="field">vCPU<input id="vm-cpus" type="number" min="2" max="64" value="${vm.cpus}"></label>
          <label class="field">Memory (MiB)<input id="vm-memory" type="number" min="4096" max="262144" step="1024" value="${vm.memory_mib}"></label>
          <label class="field">Resolution<input id="vm-resolution" value="${esc(vm.resolution)}"></label>
          <label class="field">SSH port<input id="vm-ssh" type="number" min="1024" max="65535" value="${vm.ssh_port}"></label>
          <label class="field">Guest shell<select id="vm-shell"><option value="posix" ${vm.guest_shell === "posix" ? "selected" : ""}>posix</option><option value="cmd" ${vm.guest_shell === "cmd" ? "selected" : ""}>cmd</option></select></label>
          <label class="field">Audio<select id="vm-audio"><option value="true" ${vm.audio ? "selected" : ""}>on</option><option value="false" ${!vm.audio ? "selected" : ""}>off</option></select></label>
          <label class="field full">Port forwards<input id="vm-hostfwd" value="${esc((vm.hostfwd || []).join(", "))}" placeholder="3000:3000, 8080:80"><small>Host:guest pairs, comma separated.</small></label>
        </div>
        <div class="actions"><button class="button primary" data-action="save-vm" data-path="${esc(vm.config)}">Save</button></div>
      </section>`
      : `<div class="market-empty">Open a VM tab to edit its settings.</div>`;
  } else {
    body = `<section class="settings-content">
      <div class="settings-about-row"><span>Application</span><b>macos-vm</b></div>
      <div class="settings-about-row"><span>License</span><b>AGPL-3.0-or-later</b></div>
      <div class="settings-about-row"><span>Repository</span><b>github.com/rozsazoltan/macos-vm</b></div>
      <p class="muted">QEMU and the graphics runtime are external components; this app manages them and the VM folders.</p>
    </section>`;
  }
  return `<div class="page narrow">
    <button class="back-button" data-action="home">← back to homepage</button>
    <div><span class="eyebrow">SETTINGS</span><h1>Settings</h1></div>
    <nav class="settings-tabs" role="tablist" aria-label="Settings sections">${tabs}</nav>
    ${body}
  </div>`;
}

function renderModal() {
  const host = document.getElementById("modal");
  if (!S.modal) {
    host.innerHTML = "";
    return;
  }
  if (S.modal.type === "chooser") {
    const rows = S.vms
       .map((vm) => `<button class="landing-row" data-vm-config="${esc(vm.config)}" data-action="${vm.configured === false ? "register-vm" : "open-tab"}" data-path="${esc(vm.configured === false ? vm.directory : vm.config)}"><span class="badge small">${esc(initial(vm.name))}</span><span>${esc(vm.name)}</span><small>${vm.configured === false ? "Set up" : vm.running ? "running" : "stopped"}</small></button>`)
      .join("");
    host.innerHTML = `<div class="backdrop" data-action="backdrop-close"><div class="dialog" role="dialog" aria-modal="true" aria-label="Open a VM">
      <div class="dialog-title"><div><span class="eyebrow">NEW TAB</span><h2>Open a VM</h2></div><button class="icon-button" data-action="close-modal" aria-label="Close">${icon.close}</button></div>
      <div class="landing-list" id="chooser-vm-list">${rows || '<div class="landing-empty">No VMs installed yet.</div>'}</div>
      <div class="dialog-actions"><button class="button" data-action="open-market">Browse marketplace</button><button class="button" data-action="close-modal">Cancel</button></div>
    </div></div>`;
    return;
  }
  if (S.modal.type === "register") {
    const vm = S.vms.find((item) => item.configured === false && item.directory === S.modal.directory);
    if (!vm) { S.modal = null; host.innerHTML = ""; return; }
    const fields = [
      ["register-disk", "Disk image", "disk"], ["register-opencore", "OpenCore", "opencore"],
      ["register-firmware-code", "Firmware code", "firmware_code"], ["register-firmware-vars", "Firmware vars", "firmware_vars"],
      ["register-rom", "ROM", "rom"], ["register-recovery", "Recovery image", "recovery"],
      ["register-qemu", "QEMU executable", "qemu"], ["register-bios", "BIOS", "bios"],
      ["register-runtime-bin", "Runtime bin folder", "runtime_bin"], ["register-ssh-key", "SSH key", "ssh_key"],
      ["register-ssh-user", "SSH user", "ssh_user"], ["register-mac", "MAC address", "mac"],
      ["register-cpu", "CPU model", "cpu"], ["register-hostfwd", "Port forwards", "hostfwd"],
    ].map(([id, label]) => {
      const defaults = {
        "register-ssh-user": "macos",
        "register-qemu": S.settings.runtime ? `${S.settings.runtime}/qemu-system-x86_64.exe` : "",
        "register-bios": S.settings.runtime ? `${S.settings.runtime}/pc-bios` : "",
        "register-runtime-bin": S.settings.runtime || "",
      };
      return `<label class="field">${label}<input id="${id}" value="${esc(defaults[id] || "")}" spellcheck="false"></label>`;
    }).join("");
    host.innerHTML = `<div class="backdrop"><div class="dialog registration" role="dialog" aria-modal="true" aria-label="Register VM">
      <div class="dialog-title"><div><span class="eyebrow">MANUAL SETUP</span><h2>Register ${esc(vm.name)}</h2><p class="muted">${esc(vm.directory)}</p></div><button class="icon-button" data-action="close-modal" aria-label="Close">${icon.close}</button></div>
      <div class="fields">
        <label class="field">VM name<input id="register-name" value="${esc(vm.name)}"></label>
        <label class="field">vCPU<input id="register-cpus" type="number" value="8"></label>
        <label class="field">Memory (MiB)<input id="register-memory" type="number" value="8192"></label>
        <label class="field">Resolution<input id="register-resolution" value="1920x1080"></label>
        <label class="field">SSH port<input id="register-ssh-port" type="number" value="2222"></label>
        <label class="field">Guest shell<select id="register-shell"><option value="posix">posix</option><option value="cmd">cmd</option></select></label>
        <label class="field">Audio<select id="register-audio"><option value="true">on</option><option value="false">off</option></select></label>${fields}
        <label class="field">Recovery attached<select id="register-recovery-attached"><option value="false">no</option><option value="true">yes</option></select></label>
        <label class="field">Borderless<select id="register-borderless"><option value="false">no</option><option value="true">yes</option></select></label>
        <label class="field">Free pointer<select id="register-free-pointer"><option value="true">yes</option><option value="false">no</option></select></label>
      </div>
      <div class="dialog-actions"><button class="button" data-action="close-modal">Cancel</button><button class="button primary" data-action="submit-register">Register folder</button></div>
    </div></div>`;
    return;
  }
  const version = S.versions.find((item) => item.slug === S.modal.slug);
  if (!version) {
    S.modal = null;
    host.innerHTML = "";
    return;
  }
  const job = S.install;
  if (job && (job.running || job.done)) {
    const log = (job.log || []).slice(-14).join("\n");
    host.innerHTML = `<div class="backdrop"><div class="dialog" role="dialog" aria-modal="true" aria-label="Installing macOS">
      <div class="dialog-title"><div><span class="eyebrow">INSTALLING</span><h2>macOS ${esc(version.name)}</h2></div></div>
      <p class="muted">${esc(job.phase || "")}</p>
      <pre class="modal-log">${esc(log)}</pre>
      ${job.error ? `<div class="notice warn">${esc(job.error)}</div>` : ""}
      <div class="dialog-actions">${job.done ? `<button class="button primary" data-action="close-modal">Close</button>` : `<button class="button" data-action="close-modal">Hide</button>`}</div>
    </div></div>`;
    return;
  }
  host.innerHTML = `<div class="backdrop" data-action="close-modal"><div class="dialog" role="dialog" aria-modal="true" aria-label="Install macOS">
    <div class="dialog-title"><div><span class="eyebrow">NEW VM</span><h2>macOS ${esc(version.name)}</h2></div><button class="icon-button" data-action="close-modal" aria-label="Close">${icon.close}</button></div>
    <div class="fields">
      <label class="field full">VM name<input id="install-name" value="${esc(`macOS-${version.name.replace(/\s+/g, "-")}`)}" spellcheck="false"></label>
      <label class="field">Disk (GiB)<input id="install-disk" type="number" min="64" max="2048" value="200"></label>
      <label class="field">vCPU<input id="install-cpus" type="number" min="2" max="64" value="8"></label>
      <label class="field">Memory (MiB)<input id="install-memory" type="number" min="4096" max="262144" step="1024" value="8192"></label>
      <label class="field">Resolution<input id="install-resolution" value="1920x1080"></label>
    </div>
    <div class="notice">This downloads the macOS ${esc(version.name)} recovery image from Apple and writes the VM under ${esc(S.settings.vm_root)}. It uses your local Weims runtime and can take several minutes.</div>
    <div class="dialog-actions"><button class="button" data-action="close-modal">Cancel</button><button class="button primary" data-action="start-install" data-slug="${esc(version.slug)}">Install</button></div>
  </div></div>`;
}

function read(name) {
  const node = document.getElementById(name);
  return node ? node.value.trim() : "";
}

function openTab(path) {
  if (!vmFor(path)) return;
  if (vmFor(path).configured === false) return;
  if (!S.tabs.includes(path)) S.tabs.push(path);
  S.active = path;
  S.view = "vm";
  S.modal = null;
  S.consoleFollow[path] = true;
  render();
  refreshLog(path, true);
}

async function startVm(path) {
  if (S.starting[path]) return;
  S.starting[path] = true;
  syncVmAction(path);
  try {
    await api("/api/start", { config: path });
    delete S.starting[path];
    await load();
  } catch (error) {
    delete S.starting[path];
    syncVmAction(path);
    toast(error.message, true);
    refreshLiveState();
  }
}

async function stopVm(path) {
  try {
    const result = await api("/api/stop", { config: path });
    await load();
    if (result.message) toast(result.message);
  } catch (error) {
    toast(error.message, true);
  }
}

async function runTest(path) {
  const project = read("test-project");
  const command = read("test-command");
  if (!project || !command) return toast("Project folder and command are required.", true);
  output(path, "project", project);
  output(path, "command", command);
  output(path, "test", "Starting the VM and injecting the project...");
  const node = document.getElementById("test-output");
  if (node) node.textContent = output(path, "test");
  try {
    const result = await api("/api/test", { config: path, project, command });
    output(path, "test", `${result.output || ""}\n\nExit code: ${result.code}`);
  } catch (error) {
    output(path, "test", `Failed: ${error.message}`);
  }
  const again = document.getElementById("test-output");
  if (again) again.textContent = output(path, "test");
}

async function refreshLog(path, quiet = false) {
  try {
    const result = await api("/api/log", { config: path });
    output(path, "console", result.log || "No log yet.");
    if (S.active !== path || S.view !== "vm") return;
    const node = document.getElementById("console");
    if (!node) return;
    const follow = S.consoleFollow[path] ?? true;
    const previous = node.scrollTop;
    node.textContent = output(path, "console");
    S.consoleFollow[path] = follow;
    node.scrollTop = follow ? node.scrollHeight : previous;
    syncJumpButton(node);
  } catch (error) {
    if (!quiet) toast(error.message, true);
  }
}

function consoleAtBottom(node) {
  return node.scrollHeight - node.scrollTop - node.clientHeight < 28;
}

function syncJumpButton(node) {
  const button = node.closest(".console-wrap")?.querySelector("[data-action='jump-latest']");
  if (button) button.hidden = consoleAtBottom(node);
}

async function registerVm(directory) {
  const value = (id) => document.getElementById(id)?.value.trim() || "";
  const optionalPath = (id) => value(id) || null;
  const profile = {
    name: value("register-name"), cpus: Number(value("register-cpus")), memory_mib: Number(value("register-memory")),
    resolution: value("register-resolution"), ssh_port: Number(value("register-ssh-port")),
    guest_shell: value("register-shell"), audio: value("register-audio") === "true",
    disk: value("register-disk"), opencore: value("register-opencore"), firmware_code: value("register-firmware-code"),
    firmware_vars: value("register-firmware-vars"), rom: value("register-rom"), recovery: optionalPath("register-recovery"),
    qemu: value("register-qemu"), bios: value("register-bios"), runtime_bin: value("register-runtime-bin"),
    ssh_key: optionalPath("register-ssh-key"), ssh_user: value("register-ssh-user"), mac: value("register-mac"),
    cpu: value("register-cpu"), hostfwd: value("register-hostfwd").split(",").map((item) => item.trim()).filter(Boolean),
    recovery_attached: value("register-recovery-attached") === "true",
    borderless: value("register-borderless") === "true", free_pointer: value("register-free-pointer") === "true",
  };
  if (!profile.cpu) delete profile.cpu;
  const showError = (message) => {
    let node = document.querySelector(".registration-error");
    if (!node) {
      node = document.createElement("div");
      node.className = "notice warn registration-error";
      document.querySelector(".dialog-actions")?.before(node);
    }
    if (node) node.textContent = message;
  };
  if (!profile.name || !profile.disk || !profile.opencore || !profile.firmware_code || !profile.firmware_vars || !profile.rom || !profile.qemu || !profile.bios || !profile.runtime_bin) {
    showError("Name and all required disk, firmware, ROM, and runtime paths are required.");
    return;
  }
  try {
    await api("/api/register", { directory, profile });
    S.modal = null;
    await load();
    toast("VM folder registered.");
  } catch (error) {
    showError(error.message);
  }
}

function syncVmAction(path) {
  if (S.active !== path || S.view !== "vm") return;
  const vm = vmFor(path);
  if (!vm) return;
  const starting = Boolean(S.starting[path]);
  const stopping = !starting && (vm.status === "stopping" || vm.status === "shutdown");
  const label = starting ? "starting" : vm.status || (vm.running ? "running" : "stopped");
  const cls = statusClass(vm);
  const status = document.querySelector("[data-vm-status]");
  if (status && (status.dataset.label !== label || status.dataset.cls !== cls)) {
    status.className = `status ${cls}`;
    status.innerHTML = `<i></i>${esc(label)}`;
    status.dataset.label = label;
    status.dataset.cls = cls;
  }
  const action = document.querySelector(".vm-head .actions [data-vm-action]");
  const state = starting ? "starting" : stopping ? "stopping" : vm.running ? "stop" : "start";
  if (action && action.dataset.state !== state) action.outerHTML = starting
    ? `<button class="button" data-vm-action data-state="starting" disabled>Starting...</button>`
    : stopping
      ? `<button class="button" data-vm-action data-state="stopping" disabled>Stopping...</button>`
      : vm.running
        ? `<button class="button" data-action="stop-vm" data-vm-action data-state="stop" data-path="${esc(vm.config)}">Stop</button>`
        : `<button class="button primary" data-action="start-vm" data-vm-action data-state="start" data-path="${esc(vm.config)}">Start</button>`;
}

async function refreshLiveState() {
  try {
    const data = await api("/api/vms");
    const previous = S.vms.map((vm) => `${vm.config}\t${vm.configured}`).sort().join("\n");
    S.vms = data.vms || S.vms;
    const membershipChanged = previous !== S.vms.map((vm) => `${vm.config}\t${vm.configured}`).sort().join("\n");
    renderChrome();
    if (membershipChanged && S.view === "home") renderView();
    if (membershipChanged && S.modal?.type === "chooser") {
      const list = document.getElementById("chooser-vm-list");
      if (list) list.innerHTML = S.vms.map((vm) => `<button class="landing-row" data-vm-config="${esc(vm.config)}" data-action="${vm.configured === false ? "register-vm" : "open-tab"}" data-path="${esc(vm.configured === false ? vm.directory : vm.config)}"><span class="badge small">${esc(initial(vm.name))}</span><span>${esc(vm.name)}</span><small>${vm.configured === false ? "Set up" : vm.running ? "running" : "stopped"}</small></button>`).join("") || '<div class="landing-empty">No VMs installed yet.</div>';
    }
    document.querySelectorAll(".landing-row[data-vm-config]").forEach((row) => {
      const vm = vmFor(row.dataset.vmConfig);
      const label = row.querySelector("small");
      if (vm && label) label.textContent = vm.configured === false ? "Needs setup" : vm.running ? "running" : "stopped";
    });
    const vm = activeVm();
    if (!vm || S.view !== "vm") return;
    syncVmAction(vm.config);
  } catch (_) {}
}

async function saveGlobal() {
  const vmRoot = read("settings-root");
  const runtime = read("settings-runtime");
  const animations = document.getElementById("settings-animations")?.checked ?? true;
  if (!vmRoot) return toast("VM folder is required.", true);
  try {
    await api("/api/settings", { vm_root: vmRoot, runtime, animations });
    toast("Settings saved.");
    await load();
  } catch (error) {
    toast(error.message, true);
  }
}

async function saveVm(path) {
  const cpus = Number(read("vm-cpus"));
  const memory = Number(read("vm-memory"));
  const ssh = Number(read("vm-ssh"));
  const hostfwd = read("vm-hostfwd")
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
  try {
    await api("/api/config", {
      config: path,
      cpus,
      memory_mib: memory,
      resolution: read("vm-resolution"),
      ssh_port: ssh,
      guest_shell: read("vm-shell"),
      audio: read("vm-audio") === "true",
      hostfwd,
    });
    toast("VM settings saved.");
    await load();
  } catch (error) {
    toast(error.message, true);
  }
}

async function finishWizard() {
  const vmRoot = read("wizard-root") || S.draftRoot;
  const runtime = read("wizard-runtime") || S.draftRuntime;
  if (!vmRoot) return toast("Choose a VM folder.", true);
  try {
    await api("/api/settings", { vm_root: vmRoot, runtime, animations: true });
    await load();
    toast("Workspace ready.");
  } catch (error) {
    toast(error.message, true);
  }
}

function pollInstall() {
  if (S.installPoll) return;
  S.installPoll = setInterval(async () => {
    try {
      const job = await api("/api/install");
      S.install = job;
      renderModal();
      if (job.done) {
        clearInterval(S.installPoll);
        S.installPoll = null;
        if (job.error) toast(job.error, true);
        await load();
        if (job.config) openTab(job.config);
        S.modal = null;
        renderModal();
      }
    } catch (error) {
      clearInterval(S.installPoll);
      S.installPoll = null;
      toast(error.message, true);
    }
  }, 1200);
}

function startInstall(slug) {
  const name = read("install-name");
  const disk = Number(read("install-disk"));
  const cpus = Number(read("install-cpus"));
  const memory = Number(read("install-memory"));
  const resolution = read("install-resolution");
  if (!name) return toast("VM name is required.", true);
  S.install = { running: true, phase: "Preparing", log: [] };
  renderModal();
  api("/api/install", { version: slug, name, disk_gib: disk, cpus, memory_mib: memory, resolution })
    .then((job) => {
      S.install = job;
      renderModal();
      pollInstall();
    })
    .catch((error) => {
      S.install = { running: false, done: true, error: error.message, log: [error.message] };
      renderModal();
      toast(error.message, true);
    });
}

document.addEventListener("click", (event) => {
  const node = event.target.closest("[data-action]");
  if (!node) return;
  const action = node.dataset.action;
  const path = node.dataset.path;
  if (node.classList.contains("backdrop") && event.target !== node) return;
  switch (action) {
    case "home":
      S.view = "home";
      S.modal = null;
      render();
      break;
    case "marketplace":
      S.view = "market";
      S.modal = null;
      render();
      break;
    case "open-market":
      S.view = "market";
      S.modal = null;
      render();
      break;
    case "settings":
    case "open-settings":
      S.view = "settings";
      S.modal = null;
      render();
      break;
    case "new-tab":
      S.modal = { type: "chooser" };
      renderModal();
      break;
    case "open-tab":
      openTab(path);
      break;
    case "register-vm":
      S.modal = { type: "register", directory: path };
      renderModal();
      break;
    case "close-tab":
      S.tabs = S.tabs.filter((item) => item !== path);
      if (S.active === path) S.active = S.tabs[0] || null;
      if (!S.active) S.view = "home";
      render();
      break;
    case "start-vm":
      startVm(path);
      break;
    case "stop-vm":
      stopVm(path);
      break;
    case "run-test":
      runTest(path);
      break;
    case "refresh-log":
      refreshLog(path);
      break;
    case "jump-latest": {
      const consoleNode = document.getElementById("console");
      if (consoleNode) {
        S.consoleFollow[S.active] = true;
        consoleNode.scrollTop = consoleNode.scrollHeight;
        syncJumpButton(consoleNode);
      }
      break;
    }
    case "vm-settings":
      S.settingsTab = "VM";
      S.view = "settings";
      render();
      break;
    case "settings-tab":
      S.settingsTab = node.dataset.tab;
      render();
      break;
    case "save-global":
      saveGlobal();
      break;
    case "save-vm":
      saveVm(path);
      break;
    case "detect-runtime":
      if (S.runtimes[0]) {
        const input = document.getElementById("settings-runtime");
        if (input) input.value = S.runtimes[0];
        toast("Runtime found.");
      } else {
        toast("No runtime found. Point to the Weims runtime folder manually.", true);
      }
      break;
    case "use-runtime": {
      const input = document.getElementById(S.onboarded ? "settings-runtime" : "wizard-runtime");
      if (input) input.value = path;
      break;
    }
    case "wizard-next":
      if (S.onboardStep === 1) {
        const root = read("wizard-root");
        if (!root) return toast("Choose a VM folder.", true);
        S.draftRoot = root;
      } else if (S.onboardStep === 2) {
        S.draftRuntime = read("wizard-runtime");
      }
      S.onboardStep = Math.min(2, S.onboardStep + 1);
      render();
      break;
    case "wizard-back":
      S.onboardStep = Math.max(0, S.onboardStep - 1);
      render();
      break;
    case "wizard-finish":
      finishWizard();
      break;
    case "install-version":
      S.modal = { type: "install", slug: node.dataset.slug };
      renderModal();
      break;
    case "start-install":
      startInstall(node.dataset.slug);
      break;
    case "submit-register":
      registerVm(S.modal?.directory);
      break;
    case "close-modal":
      S.modal = null;
      renderModal();
      break;
    case "backdrop-close":
      if (event.target === node) {
        S.modal = null;
        renderModal();
      }
      break;
  }
});

const resizeCursor = {
  North: "ns-resize", South: "ns-resize", East: "ew-resize", West: "ew-resize",
  NorthEast: "nesw-resize", SouthWest: "nesw-resize",
  NorthWest: "nwse-resize", SouthEast: "nwse-resize",
};

function resizeEdge(event) {
  const inset = 5;
  const left = event.clientX < inset;
  const right = event.clientX > window.innerWidth - inset;
  const top = event.clientY < inset;
  const bottom = event.clientY > window.innerHeight - inset;
  if (top && left) return "NorthWest";
  if (top && right) return "NorthEast";
  if (bottom && left) return "SouthWest";
  if (bottom && right) return "SouthEast";
  if (top) return "North";
  if (bottom) return "South";
  if (left) return "West";
  if (right) return "East";
  return "";
}

document.addEventListener("click", (event) => {
  const button = event.target.closest("[data-window]");
  if (button && window.ipc) window.ipc.postMessage(button.dataset.window);
});

document.addEventListener("mousedown", (event) => {
  if (event.button !== 0 || !window.ipc) return;
  const edge = resizeEdge(event);
  if (edge) return window.ipc.postMessage(`resize:${edge}`);
  if (document.getElementById("chrome")?.contains(event.target) && !event.target.closest("button, input, a")) {
    window.ipc.postMessage("drag");
  }
});

document.addEventListener("mousemove", (event) => {
  if (!window.ipc) return;
  document.body.style.cursor = resizeCursor[resizeEdge(event)] || "";
});

document.addEventListener("mouseleave", () => {
  document.body.style.cursor = "";
});

document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && S.modal) {
    S.modal = null;
    renderModal();
  }
});

load().catch((error) => toast(error.message, true));
S.livePoll = setInterval(() => {
  if (S.livePollBusy) return;
  S.livePollBusy = true;
  Promise.resolve()
    .then(() => refreshLiveState())
    .then(() => S.view === "vm" && S.active ? refreshLog(S.active, true) : null)
    .finally(() => { S.livePollBusy = false; });
}, 1800);
document.addEventListener("scroll", (event) => {
  if (event.target.id !== "console" || !S.active) return;
  const node = event.target;
  S.consoleFollow[S.active] = consoleAtBottom(node);
  syncJumpButton(node);
}, true);
