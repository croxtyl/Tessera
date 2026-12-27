// Runs one Element Desktop on a hidden display and does what the test asks for.
// Every line on standard input is a request in JSON, every line on standard output its answer.
// Needs gamescope, dbus-run-session and, for the sign-in, a server with password accounts.
import { spawn, execFileSync } from "node:child_process";
import { createInterface } from "node:readline";
import https from "node:https"; import fs from "node:fs"; import os from "node:os"; import path from "node:path";

const app = process.env.ELEMENT_DESKTOP, server = process.env.TESSERA_TEST_HS, name = process.env.TESSERA_TEST_NAME ?? "tessera.test";
const [user, password, mode] = process.argv.slice(2);
const sleep = ms => new Promise(r => setTimeout(r, ms));
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "tessera-element-")), port = 10000 + process.pid % 11000, web = port + 11000; // Below the ports that the system hands out, and different for each that runs.

// The server's name leads nowhere, so its public settings are answered from here.
execFileSync("openssl", ["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", dir + "/k", "-out", dir + "/c", "-days", "2", "-subj", "/CN=" + name], { stdio: "ignore" });
https.createServer({ key: fs.readFileSync(dir + "/k"), cert: fs.readFileSync(dir + "/c") }, (q, r) => {
    r.writeHead(q.url === "/.well-known/matrix/client" ? 200 : 404, { "content-type": "application/json", "access-control-allow-origin": "*", "access-control-allow-headers": "*" });
    r.end(JSON.stringify({ "m.homeserver": { base_url: server }, "org.matrix.msc4143.rtc_foci": [{ type: "livekit", livekit_service_url: process.env.TESSERA_TEST_RTC ?? "http://127.0.0.1:18081" }] }));
}).listen(web, "127.0.0.1");

const home = dir + "/home", run = dir + "/run"; fs.mkdirSync(home); fs.mkdirSync(run, { mode: 0o700 });
fs.mkdirSync(dir + "/profile"); fs.writeFileSync(dir + "/profile/config.json", JSON.stringify({ default_server_config: { "m.homeserver": { base_url: server, server_name: name } }, show_labs_settings: true }));
const env = { ...process.env, HOME: home, XDG_RUNTIME_DIR: run, XDG_CONFIG_HOME: home + "/c", XDG_CACHE_HOME: home + "/x", XDG_DATA_HOME: home + "/d" };
for (const v of ["WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "HYPRLAND_INSTANCE_SIGNATURE"]) delete env[v];
const log = fs.openSync(process.env.ELEMENT_LOG ?? dir + "/log", "w");
const child = spawn("dbus-run-session", ["--", "gamescope", "--backend", "headless", "-W", "1280", "-H", "860", "--", app, "--profile-dir", dir + "/profile", "--no-update", "--storage-mode=force-plaintext",
    "--remote-debugging-port=" + port, "--remote-debugging-address=127.0.0.1", "--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream", "--ignore-certificate-errors",
    `--host-resolver-rules=MAP ${name}:443 127.0.0.1:${web}`, "--autoplay-policy=no-user-gesture-required"], { env, stdio: ["ignore", log, log], detached: true });
const end = code => { try { process.kill(-child.pid, "SIGTERM"); } catch {} setTimeout(() => { try { process.kill(-child.pid, "SIGKILL"); } catch {} fs.rmSync(dir, { recursive: true, force: true }); process.exit(code); }, 700); };
process.on("SIGTERM", () => end(1));

class Target {
    static async open(url) {
        const t = new Target(); t.ws = new WebSocket(url); t.n = 0; t.open = new Map(); t.contexts = new Map(); t.errors = [];
        await new Promise((a, b) => { t.ws.onopen = a; t.ws.onerror = b; });
        t.ws.onmessage = e => { const m = JSON.parse(e.data), p = m.params;
            if (m.id) { t.open.get(m.id)?.(m); t.open.delete(m.id); }
            else if (m.method === "Runtime.executionContextCreated") t.contexts.set(p.context.id, p.context);
            else if (m.method === "Runtime.executionContextDestroyed") t.contexts.delete(p.executionContextId);
            else if (m.method === "Runtime.executionContextsCleared") t.contexts.clear();
            else if (m.method === "Runtime.exceptionThrown") t.errors.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text); };
        await t.call("Runtime.enable"); await t.call("Page.enable"); return t;
    }
    call(method, params = {}) { return new Promise(r => { const id = ++this.n; this.open.set(id, r); this.ws.send(JSON.stringify({ id, method, params })); }); }
    async eval(expression, contextId) {
        const r = await this.call("Runtime.evaluate", { expression, contextId, awaitPromise: true, returnByValue: true, userGesture: true });
        if (r.error) throw new Error(r.error.message);
        if (r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? r.result.exceptionDetails.text);
        return r.result.result.value;
    }
}
const targets = async () => (await fetch(`http://127.0.0.1:${port}/json`)).json();
let page;
const until = async (what, js, ms = 30000) => { let last; for (const stop = Date.now() + ms; Date.now() < stop; await sleep(150)) { try { last = await page.eval(js); if (last) return last; } catch (e) { last = e.message; } } throw new Error(`no ${what}: ${last}; page: ${(await page.eval("document.body.innerText.slice(0,500)"))}`); };

/** Where Element Call runs: a frame of the page, or a page of its own. */
let own;
const call = async () => {
    for (const c of page.contexts.values()) { if (!c.auxData?.isDefault) continue; try { if ((await page.eval("location.href", c.id)).includes("element-call")) return [page, c.id]; } catch {} }
    const found = (await targets()).find(t => t.url.includes("element-call"));
    if (!found) throw new Error("Element Call isn't open");
    if (own?.url !== found.webSocketDebuggerUrl) own = { url: found.webSocketDebuggerUrl, target: await Target.open(found.webSocketDebuggerUrl) };
    return [own.target, undefined];
};

const TOOLS = `window.T = {
    get cli() { return window.mxMatrixClientPeg.get(); }, get crypto() { return this.cli.getCrypto(); },
    room(id) { return this.cli.getRoom(id); },
    events(id) { const r = this.room(id); return r ? [...r.getLiveTimeline().getEvents(), ...r.getThreads().flatMap(t => t.events)] : []; },
    event(id, text) { return this.events(id).findLast(e => e.getContent().body === text && !e.isRedacted()); },
    tile(event) { return document.querySelector('[data-scroll-tokens="' + event + '"]') ?? document.querySelector('[data-event-id="' + event + '"]'); },
    // The mark differs between versions of Element.
    tiles() { return [...document.querySelectorAll('[data-testid=event-tile], .mx_EventTile')]; },
    voice() { return this.tiles().find(e => e.querySelector('button.mx_PlayPauseButton')); },
    reaction(key) { return this.tiles().flatMap(e => [...e.querySelectorAll('button')]).find(b => b.innerText.trim().startsWith(key)); },
    shows(text, within = '.mx_EventTile_body') { return [...document.querySelectorAll(within)].some(e => e.textContent.trim() === text); },
    seen(e) { return !!e && e.getClientRects().length > 0; },
    label(b) { return b.getAttribute('aria-label') ?? (b.getAttribute('aria-labelledby') ?? '').split(' ').map(i => document.getElementById(i)?.textContent ?? '').join(' ').trim(); },
    button(text, within = document) { return [...within.querySelectorAll('button,[role=button],[role=menuitem],a')].filter(b => this.seen(b)).find(b => text instanceof RegExp ? text.test(b.innerText) || text.test(this.label(b)) : b.innerText.trim() === text || this.label(b) === text); },
    press(text, within) { const b = this.button(text, within); if (!b || b.disabled) return false; b.click(); return true; },
    /** The colours on both sides of a video, to know our test picture (red, blue) from a black one. */
    sides(v) { if (!v || v.videoWidth < 50) return null; const c = document.createElement('canvas'); c.width = v.videoWidth; c.height = v.videoHeight; const g = c.getContext('2d'); g.drawImage(v, 0, 0); const at = x => [...g.getImageData(c.width * x | 0, c.height / 2 | 0, 1, 1).data]; return [at(.12), at(.88)]; },
    ours(v) { const s = this.sides(v); if (!s) return false; const red = c => c[0] > 150 && c[2] < 100, blue = c => c[2] > 90 && c[0] < 100; return (red(s[0]) && blue(s[1])) || (red(s[1]) && blue(s[0])); },
}; true`;

const does = {
    async page({ js }) { return page.eval(js); },
    async call({ js }) { const [t, c] = await call(); await t.eval("window.T ? true : " + TOOLS.replace(/^window\.T = /, "(window.T = ").replace(/; true$/, ", true)"), c); return t.eval(js, c); },
    /** Types into what has the focus, as a person would. */
    async type({ text }) { await page.call("Input.insertText", { text }); return true; },
    async key({ key, code, vk }) { for (const type of ["rawKeyDown", "char", "keyUp"]) { if (type === "char" && key !== "Enter") continue; await page.call("Input.dispatchKeyEvent", { type, key, code: code ?? key, windowsVirtualKeyCode: vk, text: key === "Enter" ? "\r" : undefined }); } return true; },
    async shot({ file }) { const r = await page.call("Page.captureScreenshot", { format: "png" }); if (r.result) fs.writeFileSync(file, Buffer.from(r.result.data, "base64")); return true; },
    async errors() { return page.errors; },
};

try {
    for (let i = 0; i < 120 && !page; i++) { await sleep(250); try { const t = (await targets()).find(t => t.type === "page" && t.url.startsWith("vector")); if (t) page = await Target.open(t.webSocketDebuggerUrl); } catch {} }
    if (!page) throw new Error("Element didn't open");
    await until("welcome page", "document.body.innerText.includes('Sign in')", 45000);
    await page.eval("location.hash='#/login'"); await until("sign-in form", "!!document.querySelector('input[type=password]')");
    for (const [field, text] of [["input[name=username]", user], ["input[type=password]", password]]) { await page.eval(`document.querySelector('${field}').focus()`); await page.call("Input.insertText", { text }); }
    await until("sign-in button", "(()=>{const b=document.querySelector('.mx_Login_submit');if(!b||b.disabled)return false;b.click();return true})()");
    await until("first sync", "!!window.mxMatrixClientPeg?.get()?.isInitialSyncComplete() && !!window.mxMatrixClientPeg.get().getCrypto()", 45000);
    await page.eval(TOOLS);
    // Asks about a backup right away, above everything else.
    if (mode !== "second") page.eval("setInterval(() => { T.press('Not now', document.querySelector('.mx_ToastContainer') ?? document.createElement('div')); if (document.body.innerText.includes('Introducing Sections')) T.press('Ok'); T.press(/^Scroll to most recent messages$/); }, 500); 1");
    // A second session is first asked to prove itself; the test decides how.
    if (mode !== "second") await until("main view", "!!document.querySelector('.mx_MatrixChat, .mx_LoggedInView, .mx_LeftPanel, nav')");
    console.log(JSON.stringify({ ready: await page.eval("T.cli.getSafeUserId() + ' ' + T.cli.getDeviceId()") }));
} catch (e) { console.log(JSON.stringify({ error: e.message })); end(1); }

for await (const line of createInterface({ input: process.stdin })) {
    const ask = JSON.parse(line); let out;
    try { out = { value: (await does[ask.do](ask)) ?? null }; } catch (e) { out = { error: String(e.message ?? e).slice(0, 600) }; }
    console.log(JSON.stringify(out));
}
end(0);
