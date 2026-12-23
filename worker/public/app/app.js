// Alo: the family's web app. Plain JavaScript, no build step.
"use strict";

const state = { me: null, familyId: null, tab: "home", events: [], lastRead: 0, lang: "en", screen: "loading", sentTo: null };
const $ = (sel) => document.querySelector(sel);

// ---------- words (English, 简体中文) ----------
// Only what's shown changes with the language. Values sent to the server never do.

const WORDS = {
  alo: ["Alo", "阿洛"],
  loading: ["Loading…", "加载中…"],
  family_label: ["Family", "家庭"],
  language_label: ["Language", "语言"],
  tab_home: ["Home", "首页"],
  tab_activity: ["Activity", "动态"],
  tab_family: ["Family", "家人"],

  // general
  went_wrong: [(code) => `Something went wrong (${code})`, (code) => `出了点问题（${code}）`],
  signed_out: ["signed out", "已退出登录"],
  never: ["never", "从未"],
  just_now: ["just now", "刚刚"],
  min_ago: [(n) => `${n} min ago`, (n) => `${n} 分钟前`],
  h_ago: [(n) => `${n} h ago`, (n) => `${n} 小时前`],
  save: ["Save", "保存"],
  saved: ["Saved", "已保存"],
  cancel: ["Cancel", "取消"],
  done: ["Done", "好了"],

  // sign in
  email_placeholder: ["you@example.com", "you@example.com"],
  check_email: ["Check your email", "去邮箱看看"],
  sent_link: [(e) => `We sent a sign-in link to ${e}. Open it on this device.`,
    (e) => `登录链接已经发到 ${e}，请在这台设备上打开。`],
  nothing_arrived: ["Nothing arrived? Check spam, or ask whoever set this up to add your address.",
    "没收到？看看垃圾邮件，或者请设置阿洛的家人把你的邮箱加进来。"],
  sign_in: ["Sign in", "登录"],
  sign_in_intro: ["Enter your email and we'll send you a sign-in link. No password needed.",
    "输入你的邮箱，我们会发一个登录链接给你，不用密码。"],
  send_link: ["Send me a link", "发登录链接给我"],

  // create family / your name
  default_family_name: ["Grandma's helpers", "妈妈的帮手们"],
  welcome: ["Welcome!", "欢迎！"],
  welcome_intro: ["Start a family group. You can add more helpers (brothers, sisters, parents) and the PCs you look after.",
    "先建一个家庭群组。之后可以把兄弟姐妹等其他家人加进来一起帮忙，也可以添加你要照看的电脑。"],
  family_name: ["Family name", "家庭名称"],
  create: ["Create", "创建"],
  name_placeholder: ["e.g. Sam", "比如：小明"],
  what_call_you: ["What should the helper call you?", "阿洛该怎么称呼你？"],
  what_call_you_note: ["It says things like “I've let Sam know” and “Sam is connecting to help you.”",
    "它会说“我已经告诉小明了”“小明正在连上来帮你”这样的话。"],

  // notifications
  ios_banner: ["To get alerts on this iPhone: tap the Share button, then “Add to Home Screen”, and open the app from there.",
    "想在这部 iPhone 上收到提醒：点“分享”按钮，选“添加到主屏幕”，以后从主屏幕打开这个应用。"],
  push_blocked: ["Notifications are blocked for this site. Allow them in your browser settings to get scam alerts.",
    "这个网站的通知被关掉了。请在浏览器设置里允许通知，才能收到防骗提醒。"],
  push_ask: ["Turn on notifications so you hear about scams and help requests straight away.",
    "打开通知，遇到诈骗或者爸妈需要帮忙时，你会第一时间知道。"],
  turn_on: ["Turn on", "打开"],
  push_not_allowed: ["Notifications weren't allowed.", "没有允许通知。"],
  push_on: ["Notifications are on. You should see a test one now.", "通知已打开，你应该马上会收到一条测试通知。"],
  push_test_failed: ["Saved, but the test didn't send.", "已保存，但测试通知没发出去。"],
  push_failed: [(m) => `Couldn't turn on notifications: ${m}`, (m) => `打不开通知：${m}`],

  // device card
  online: ["online", "在线"],
  offline: ["offline", "离线"],
  online_now: ["Online", "在线"],
  persons_pc: [(n) => `${n}'s PC`, (n) => `${n}的电脑`],
  last_seen: [(a) => `Last seen ${a}`, (a) => `上次在线：${a}`],
  last_asked: [(a) => `Last asked ${a}: `, (a) => `上次提问（${a}）：`],
  no_questions: ["No questions yet.", "还没有问过问题。"],
  today_cost: [(a, b) => `Today ${a} of ${b} cap`, (a, b) => `今天已用 ${a}，上限 ${b}`],
  week_cost: [(a) => `7 days ${a}`, (a) => `近 7 天 ${a}`],
  bars_title: ["Cost per day, last 7 days", "近 7 天每天的花费"],
  bar_title: [(day, cost, n) => `${day}: ${cost}, ${n} requests`, (day, cost, n) => `${day}：${cost}，${n} 次请求`],
  connect: ["Connect", "连接"],
  settings: ["Settings", "设置"],
  fix_it: ["Fix it", "修一修"],

  // fix it
  fix_it_title: [(n) => `Fix ${n}'s PC`, (n) => `修一修${n}的电脑`],
  fix_intro: ["If their PC is online, these happen on it straight away.", "对方电脑在线的话，这些操作会马上在那边执行。"],
  cmd_restart: ["Restart Alo", "重启阿洛"],
  cmd_find_mic: ["Find the microphone again", "重新找麦克风"],
  cmd_update: ["Check for updates", "检查更新"],
  cmd_self_test: ["Run a self-test", "做一次自检"],
  say_label: ["Send a message to read aloud", "发一句话，让阿洛念给对方听"],
  say_placeholder: ["e.g. I'll call you at six", "比如：我六点给你打电话"],
  say_empty: ["Type a message first.", "请先写一句话。"],
  send: ["Send", "发送"],
  sent: ["Sent", "已发送"],
  pc_offline: ["Their PC is offline", "对方的电脑不在线"],
  self_test_results: ["Latest self-test", "最近一次自检"],
  no_self_test: ["No self-test yet.", "还没有做过自检。"],
  self_test_waiting: ["Waiting for their PC to report back…", "正在等对方电脑回报结果…"],
  checked_ago: [(a) => `Checked ${a}`, (a) => `检查时间：${a}`],
  check_ok: ["passed", "通过"],
  check_failed: ["failed", "没通过"],
  pc_devices: ["Sound on their PC", "对方电脑的声音设备"],
  using_mic: [(n) => `Microphone: ${n}`, (n) => `麦克风：${n}`],
  using_speaker: [(n) => `Speaker: ${n}`, (n) => `扬声器：${n}`],
  alo_version: [(v) => `Alo version ${v}`, (v) => `阿洛版本：${v}`],
  reported_ago: [(a) => `Reported ${a}`, (a) => `上报时间：${a}`],
  not_known: ["not known", "不清楚"],
  no_devices_report: ["Their PC hasn't listed its sound devices yet.", "对方电脑还没有列出它的声音设备。"],

  // home
  add_pc_button: ["+ Add a PC", "+ 添加电脑"],
  latest_alerts: ["Latest alerts", "最新提醒"],
  nothing_yet_good: ["Nothing yet. That's good news.", "暂时没有提醒，这是好事。"],

  // add a PC
  pc_added: ["PC added. The helper is ready on their screen.", "电脑添加好了，阿洛已经在对方的屏幕上准备好了。"],
  add_pc: ["Add a PC", "添加电脑"],
  add_pc_intro: ["After the helper is installed, their screen shows a 6-digit code. Type it here.",
    "阿洛装好以后，对方的屏幕上会显示一个 6 位数字，把它输入到这里。"],
  default_person_name: ["Grandma", "妈妈"],
  their_name_called: ["Their name (what the helper calls them)", "对方的称呼（阿洛会这样叫他们）"],
  add_pc_submit: ["Add PC", "添加"],

  // remote help
  help_title: [(n) => `Connect to ${n}'s PC`, (n) => `连接${n}的电脑`],
  help_asking: [(n) => `Asking ${n}… A card on their screen says who you are and waits for them to press Yes. It helps to be on the phone with them.`,
    (n) => `正在问${n}…… 对方屏幕上会显示你是谁，等对方按“好”。最好同时给对方打个电话。`],
  help_asking_open: [(n) => `Connecting to ${n}'s PC… It tells them you're coming.`, (n) => `正在连接${n}的电脑…… 阿洛会先告诉对方你要连上来。`],
  help_password: ["Password for this visit", "这次连接的密码"],
  help_open: ["You're let in. The password works for this visit only.", "可以连接了。密码只在这一次有效。"],
  help_declined: [(n) => `${n} pressed No.`, (n) => `${n}按了“不用了”。`],
  help_no_answer: ["Nobody answered. Give them a ring and try again.", "没有人回应。打个电话问问，再试一次。"],
  help_failed: ["Their PC couldn't start the connection. Try once more. If it keeps failing, restart their PC.", "对方的电脑没能开始连接，请再试一次。如果一直不行，重启一下对方的电脑。"],
  help_ended: ["The visit is over. Nobody can connect now.", "这次连接结束了，现在没有人能连上。"],
  help_try_again: ["Ask again", "再问一次"],
  help_finish: ["I'm finished", "我帮完了"],
  help_not_set_up: ["Remote help isn't set up on their PC yet. Run Alo's installer there again (from the Alo website) and press Yes when Windows asks. It isn't on the Mac version.",
    "对方的电脑还没有设置远程帮忙。请在那台电脑上重新运行一次阿洛的安装程序（从阿洛网站下载），Windows 询问时按“是”。Mac 版暂时没有这个功能。"],
  password_copied: ["Password copied", "密码已复制"],
  copy_password: ["Copy password", "复制密码"],
  rustdesk_id_is: ["RustDesk ID", "RustDesk ID"],
  open_rustdesk: ["Open RustDesk", "打开 RustDesk"],
  first_time_rustdesk: ["First time? Install RustDesk on this phone or computer from rustdesk.com, then press Open RustDesk (or type the ID into it).",
    "第一次用？先从 rustdesk.com 把 RustDesk 装到这部手机或这台电脑上，再点“打开 RustDesk”（或者把 ID 输入进去）。"],
  unattended_h: ["Connecting when nobody is there", "没人在的时候连接"],
  unattended_off: ["Off. Someone at the PC presses Yes each time.", "没有开启。每次都要对方按“好”。"],
  unattended_on: ["On. You can connect without anyone pressing Yes. Alo still says who is coming.", "已开启。不用对方按“好”就能连接，阿洛还是会说是谁来了。"],
  unattended_ask: ["Ask to allow it", "请对方同意开启"],
  unattended_stop: ["Turn it off", "关闭"],
  unattended_sent: ["Their PC is asking now. Someone there has to press Yes.", "对方的电脑正在询问，需要有人按“好”。"],
  unattended_stopped: ["Turned off.", "已关闭。"],

  // passkey
  passkey_title: ["Set up a passkey", "设置通行密钥"],
  passkey_why: ["Connecting to someone's PC and changing who's in the family need more than your email. A passkey uses this device's fingerprint, face or PIN. You set it up once.",
    "连接对方的电脑、更改家庭成员，光有邮箱还不够。通行密钥用这台设备的指纹、人脸或 PIN 码来确认是你本人，只需要设置一次。"],
  passkey_make: ["Set it up", "开始设置"],
  passkey_confirm_title: ["Confirm it's you", "确认是你本人"],
  passkey_confirm: ["Use your fingerprint, face or device PIN.", "请用指纹、人脸或设备的 PIN 码确认。"],
  passkey_go: ["Continue", "继续"],
  passkey_done: ["Passkey ready", "通行密钥设置好了"],
  passkey_add: ["Add a passkey", "添加通行密钥"],
  passkey_add_note: ["Add one on a second device too, so losing your phone doesn't lock you out.", "最好在另一台设备上也加一个，这样丢了手机也不会进不来。"],
  passkey_failed: ["That didn't work. Please try again.", "没有成功，请再试一次。"],
  passkey_unsupported: ["This browser can't use passkeys. Open the app in an up-to-date Chrome, Safari or Edge.", "这个浏览器不支持通行密钥，请用新版的 Chrome、Safari 或 Edge 打开。"],

  // device settings
  settings_saved_online: ["Saved. Their PC has the new settings.", "已保存，对方电脑已经用上新设置了。"],
  settings_saved_offline: ["Saved. Their PC will get them when it's back online.", "已保存，对方电脑重新上线后会用上新设置。"],
  persons_helper: [(n) => `${n}'s helper`, (n) => `${n}的阿洛`],
  their_name: ["Their name", "对方的称呼"],
  scan_enabled: ["Watch the screen for scams", "留意屏幕上的诈骗"],
  ask_before_acting: ["Ask before clicking or typing for them", "替对方点击或打字前先问一声"],
  voice_yes: ["Allow a spoken “yes” for simple actions", "简单的操作，说一声“好”就可以"],
  wake_word: ["Wake up when they say “Hey Alo” (listens on their PC only)", "对方说“嘿，阿洛”时醒来（只在对方电脑上听）"],
  alo_language: ["Language Alo speaks", "阿洛说的语言"],
  lang_en: ["English", "英语 (English)"],
  lang_zh: ["中文 (Mandarin)", "中文（普通话）"],
  lang_auto: ["Whichever they speak (English or 中文)", "对方说什么就说什么（英语或中文）"],
  share_questions: ["Show me what they ask (activity feed)", "让我看到对方问了什么（在“动态”里）"],
  hearing_speaking: ["Hearing and speaking", "听和说"],
  speech_speed: ["Speaking speed (0.6 slow – 1.4 fast)", "说话速度（0.6 慢 – 1.4 快）"],
  alo_volume: ["Alo's loudness (0.3 quiet – 1.5 loud)", "阿洛的音量（0.3 小声 – 1.5 大声）"],
  sentence_gap: ["Pause between sentences (seconds)", "句子之间停顿（秒）"],
  end_pause: ["Wait after they stop talking (seconds; longer if they pause mid-sentence)", "对方说完后等多久（秒；说话常停顿的话就设长一点）"],
  chimes: ["Little sounds when Alo starts and stops listening", "阿洛开始听和停止听的时候，发出提示音"],
  interrupt: ["Let them talk over Alo to stop it or ask something new", "允许对方打断阿洛，让它停下或者问别的"],
  auto_volume: ["If their sound or microphone is off, Alo may turn it on", "如果对方的声音或麦克风关了，阿洛可以帮忙打开"],
  help_key_label: ["A key that calls Alo from anywhere", "随时叫阿洛的按键"],
  mic_label: ["Microphone", "麦克风"],
  speaker_label: ["Speaker", "扬声器"],
  device_auto: ["Automatic", "自动"],
  devices_note: ["Open Alo's settings on the PC once to list its devices", "在对方电脑上打开一次阿洛的设置，这里就会列出它的设备"],
  quiet_hours: ["Quiet hours", "安静时段"],
  quiet_off: ["Off", "不设"],
  quiet_on: ["Set a time", "设定时间"],
  quiet_from: ["From", "从"],
  quiet_to: ["To", "到"],
  quiet_note: ["By the clock on their PC.", "按对方电脑上的时间。"],
  night_quieter: ["Speak more quietly late in the evening", "晚上晚些时候，说话小声一点"],
  key_off: ["Off", "不用"],
  key_rctrl: ["Right Ctrl (hold to talk)", "右边的 Ctrl（按住说话）"],
  key_f9: ["F9", "F9"],
  key_f8: ["F8", "F8"],
  key_pause: ["Pause key", "Pause 键"],
  key_media: ["Play/Pause key (or a Bluetooth help button)", "播放/暂停键（或蓝牙求助按钮）"],
  change_on_pc: ["They can also change these on their PC: right-click Alo and choose Settings.",
    "对方也可以在自己电脑上改这些：右键点阿洛，选“设置”。"],
  looks_checks: ["Looks and checks", "显示和检查"],
  font_size: ["Text size", "字体大小"],
  scan_interval: ["Scam check every (seconds)", "每隔多久查一次诈骗（秒）"],
  daily_cap: ["Daily spending cap (US$)", "每天花费上限（美元）"],
  confirm_disconnect: [(n) => `Disconnect ${n}'s PC? The helper on it will stop working until it's added again.`,
    (n) => `要断开${n}的电脑吗？断开后，那台电脑上的阿洛会停止工作，直到重新添加。`],
  disconnect_pc: ["Disconnect this PC", "断开这台电脑"],

  // activity
  they: ["They", "家人"],
  asked: [(who, q) => `${who} asked: “${q}”`, (who, q) => `${who}问：“${q}”`],
  alo_said: [(m) => `Alo: ${m}`, (m) => `阿洛：${m}`],
  filter_all: ["All", "全部"],
  filter_alerts: ["Alerts", "提醒"],
  filter_questions: ["Questions", "提问"],
  clear_history: ["Delete history", "删除记录"],
  confirm_clear: ["Delete everything in this family's activity feed, for everyone? This can't be undone.", "删除这个家庭的全部动态记录（所有人都看不到了）？删除后无法恢复。"],
  nothing_here: ["Nothing here yet.", "这里还没有内容。"],

  // family
  helpers: ["Helpers", "帮手"],
  you_suffix: [" (you)", "（你）"],
  role_owner: ["owner", "管理员"],
  role_member: ["member", "成员"],
  make_owner: ["Make owner", "设为管理员"],
  confirm_remove: [(n) => `Remove ${n}?`, (n) => `要移除${n}吗？`],
  remove: ["Remove", "移除"],
  invited_note: ["Invited · they sign in with this email", "已邀请 · 对方用这个邮箱登录就能加入"],
  invite_email_placeholder: ["their@email.com", "their@email.com"],
  member_added: ["Added.", "已添加。"],
  invite_sent: ["Invite sent. They'll join when they sign in.", "邀请已发出，对方登录后就会加入。"],
  add_helper: ["Add a helper", "添加帮手"],
  add_helper_note: ["They'll get alerts too, and can connect and change settings.", "对方也会收到提醒，还可以远程连接和修改设置。"],
  invite: ["Invite", "邀请"],
  you: ["You", "我"],
  your_name: ["Your name (the helper says it out loud)", "你的称呼（阿洛会念出来）"],
  signed_in_as: [(e) => `Signed in as ${e}`, (e) => `当前登录：${e}`],
  test_notifications: ["Test notifications", "测试通知"],
  sign_out: ["Sign out", "退出登录"],
  new_group_prompt: ["Name for the new family group:", "新家庭群组的名称："],
  new_group: ["New family group", "新建家庭群组"],
};

function t(key, ...args) {
  const pair = WORDS[key];
  if (!pair) return key;
  const w = pair[state.lang === "zh" ? 1 : 0];
  return typeof w === "function" ? w(...args) : w;
}

function pickLang() {
  const saved = localStorage.getItem("lang");
  if (saved === "en" || saved === "zh") return saved;
  return (navigator.language || "").toLowerCase().startsWith("zh") ? "zh" : "en";
}

// Words that live in index.html, plus the language switch itself
function applyLang() {
  document.documentElement.lang = state.lang === "zh" ? "zh-CN" : "en";
  document.title = t("alo");
  for (const el of document.querySelectorAll("[data-t]")) el.textContent = t(el.dataset.t);
  $("#family-switch").setAttribute("aria-label", t("family_label"));
  $("#lang").setAttribute("aria-label", t("language_label"));
  for (const b of document.querySelectorAll("#lang button")) {
    const on = b.dataset.lang === state.lang;
    b.classList.toggle("active", on);
    b.setAttribute("aria-pressed", on ? "true" : "false");
  }
}

function setLang(lang) {
  if (lang === state.lang) return;
  state.lang = lang;
  localStorage.setItem("lang", lang);
  applyLang();
  if (state.screen === "signin") renderSignIn(true);
  else if (state.screen === "create") renderCreateFamily();
  else if (state.screen === "main" && state.me && family()) render();
}

// Build DOM safely (text is never parsed as HTML)
function h(tag, attrs, ...children) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === false || v === null || v === undefined) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "class") el.className = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat()) if (c !== null && c !== undefined && c !== false) el.append(c.nodeType ? c : String(c));
  return el;
}

async function api(path, options = {}) {
  const init = { method: options.method || "GET", headers: {}, credentials: "same-origin" };
  if (options.body !== undefined) {
    init.headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(options.body);
  }
  const res = await fetch(path, init);
  if (res.status === 401 && !options.allow401) { state.me = null; renderSignIn(); throw new Error(t("signed_out")); }
  const data = await res.json().catch(() => ({}));
  if (res.ok) return data;
  // needs the passkey: get it, then do the same thing again
  if ((data.code === "passkey_use" || data.code === "passkey_add") && !options.retried) {
    if (await passkeyStep(data.code === "passkey_add" ? "add" : "use")) return api(path, { ...options, retried: true });
    throw new Error(t("passkey_failed"));
  }
  throw Object.assign(new Error(data.detail || t("went_wrong", res.status)), { code: data.code, status: res.status });
}

// ---------- passkeys ----------

const toBytes = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
const fromBytes = (b) => btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

async function runPasskey(kind) {
  const o = await api("/api/passkeys/options", { method: "POST", body: { for: kind }, retried: kind === "use" });
  o.challenge = toBytes(o.challenge);
  for (const c of o.excludeCredentials || []) c.id = toBytes(c.id);
  for (const c of o.allowCredentials || []) c.id = toBytes(c.id);
  let body;
  if (kind === "add") {
    o.user.id = toBytes(o.user.id);
    const c = await navigator.credentials.create({ publicKey: o });
    body = { clientDataJSON: fromBytes(c.response.clientDataJSON), attestationObject: fromBytes(c.response.attestationObject),
      transports: c.response.getTransports ? c.response.getTransports() : [] };
    body = { id: c.id, rawId: fromBytes(c.rawId), type: c.type, clientExtensionResults: {}, response: body };
  } else {
    const c = await navigator.credentials.get({ publicKey: o });
    body = { clientDataJSON: fromBytes(c.response.clientDataJSON), authenticatorData: fromBytes(c.response.authenticatorData),
      signature: fromBytes(c.response.signature), userHandle: c.response.userHandle ? fromBytes(c.response.userHandle) : undefined };
    body = { id: c.id, rawId: fromBytes(c.rawId), type: c.type, clientExtensionResults: {}, response: body };
  }
  await api(`/api/passkeys/${kind}`, { method: "POST", body, retried: true });
}

// A small card over whatever is open. Browsers want a fresh press before they show the passkey prompt,
// so this is a button rather than a prompt out of nowhere. Gives true once it's done.
function passkeyStep(kind) {
  return new Promise((resolve) => {
    const old = $("#confirm-you");
    if (old) old.remove();
    const finish = (ok) => { box.remove(); resolve(ok); };
    const status = h("p", { class: "muted small", role: "status" }, " ");
    const go = h("button", { class: "primary", type: "button", onclick: async () => {
      if (!window.PublicKeyCredential) { status.textContent = t("passkey_unsupported"); return; }
      go.disabled = true;
      try { await runPasskey(kind); if (kind === "add") toast(t("passkey_done")); if (state.me) state.me.helper.passkey = true; finish(true); }
      catch (err) { console.info("passkey:", err && err.name, err && err.message); status.textContent = t("passkey_failed"); go.disabled = false; }
    } }, t(kind === "add" ? "passkey_make" : "passkey_go"));
    const box = h("div", { id: "confirm-you", class: "over" }, h("div", { class: "sheet-body stack", role: "dialog", "aria-modal": "true" },
      h("h2", {}, t(kind === "add" ? "passkey_title" : "passkey_confirm_title")),
      h("p", {}, t(kind === "add" ? "passkey_why" : "passkey_confirm")), status,
      h("div", { class: "row" }, go, h("button", { type: "button", onclick: () => finish(false) }, t("cancel")))));
    document.body.append(box);
    go.focus();
  });
}

function toast(text) {
  const el = $("#toast");
  el.textContent = text; el.hidden = false;
  clearTimeout(toast.timer); toast.timer = setTimeout(() => (el.hidden = true), 3500);
}

function ago(ts) {
  if (!ts) return t("never");
  const s = Date.now() / 1000 - ts;
  if (s < 90) return t("just_now");
  if (s < 3600) return t("min_ago", Math.round(s / 60));
  if (s < 86400) return t("h_ago", Math.round(s / 3600));
  return new Date(ts * 1000).toLocaleDateString(state.lang === "zh" ? "zh-CN" : undefined);
}

function lastSevenDays() {
  const out = [];
  for (let i = 6; i >= 0; i--) out.push(new Date(Date.now() - i * 86400000).toISOString().slice(0, 10));
  return out;
}
const money = (x) => `$${(x || 0).toFixed(2)}`;
const family = () => state.me && state.me.families.find((f) => f.id === state.familyId);
const roleName = (r) => (r === "owner" ? t("role_owner") : r === "member" ? t("role_member") : r);

function openSheet(...content) {
  const sheet = $("#sheet"), body = sheet.querySelector(".sheet-body");
  body.replaceChildren(...content);
  sheet.hidden = false;
  sheet.onclick = (e) => { if (e.target === sheet) closeSheet(); };
}
function closeSheet() { $("#sheet").hidden = true; }

// ---------- sign in ----------

function renderSignIn(keep) {
  state.screen = "signin";
  if (!keep) state.sentTo = null;
  $("#tabs").hidden = true; $("#family-switch").hidden = true;
  $("#title").textContent = t("alo");
  const sentView = (to) => [h("h2", {}, t("check_email")),
    h("p", {}, t("sent_link", to)),
    h("p", { class: "muted small" }, t("nothing_arrived"))];
  if (state.sentTo) {
    $("#main").replaceChildren(h("div", { class: "card stack" }, ...sentView(state.sentTo)));
    return;
  }
  const email = h("input", { type: "email", placeholder: t("email_placeholder"), autocomplete: "email", required: true });
  const form = h("form", { class: "card stack", onsubmit: async (e) => {
      e.preventDefault();
      try {
        await api("/api/auth/request", { method: "POST", body: { email: email.value }, allow401: true });
        state.sentTo = email.value;
        form.replaceChildren(...sentView(email.value));
      } catch (err) { toast(err.message); }
    } },
    h("h2", {}, t("sign_in")),
    h("p", { class: "muted" }, t("sign_in_intro")),
    email, h("button", { class: "primary", type: "submit" }, t("send_link")));
  $("#main").replaceChildren(form);
}

// ---------- data ----------

async function load() {
  try { state.me = await api("/api/me", { allow401: true }); }
  catch (err) { if (err.message.includes("401") || err.message.includes("sign in")) return renderSignIn(); toast(err.message); return; }
  if (!state.me.families.length) return renderCreateFamily();
  if (!family()) state.familyId = Number(localStorage.getItem("familyId")) || state.me.families[0].id;
  if (!family()) state.familyId = state.me.families[0].id;
  await loadEvents();
  render();
}

async function loadEvents() {
  const data = await api(`/api/families/${state.familyId}/events?limit=100`);
  state.events = data.events; state.lastRead = data.last_read_id;
}

function render() {
  state.screen = "main";
  $("#tabs").hidden = false;
  const sw = $("#family-switch");
  sw.hidden = state.me.families.length < 2;
  sw.replaceChildren(...state.me.families.map((f) => h("option", { value: f.id, selected: f.id === state.familyId }, f.name)));
  sw.onchange = async () => { state.familyId = Number(sw.value); localStorage.setItem("familyId", sw.value); await loadEvents(); render(); };
  $("#title").textContent = family().name;
  for (const b of document.querySelectorAll("#tabs button")) {
    b.classList.toggle("active", b.dataset.tab === state.tab);
    b.querySelector(".badge")?.remove();
    if (b.dataset.tab === "activity" && family().unread) b.append(h("span", { class: "badge" }, family().unread));
  }
  ({ home: renderHome, activity: renderActivity, family: renderFamily })[state.tab]();
}

function renderCreateFamily() {
  state.screen = "create";
  $("#tabs").hidden = true;
  $("#title").textContent = t("alo");
  const name = h("input", { value: t("default_family_name"), required: true });
  $("#main").replaceChildren(h("form", { class: "card stack", onsubmit: async (e) => {
      e.preventDefault();
      const f = await api("/api/families", { method: "POST", body: { name: name.value } });
      state.familyId = f.id; await load(); askName();
    } },
    h("h2", {}, t("welcome")),
    h("p", {}, t("welcome_intro")),
    h("label", {}, t("family_name")), name, h("button", { class: "primary" }, t("create"))));
}

function askName() {
  if (state.me.helper.name) return;
  const name = h("input", { placeholder: t("name_placeholder"), required: true });
  openSheet(h("form", { class: "stack", onsubmit: async (e) => {
      e.preventDefault();
      await api("/api/me", { method: "PATCH", body: { name: name.value } }); closeSheet(); load();
    } },
    h("h2", {}, t("what_call_you")),
    h("p", { class: "muted" }, t("what_call_you_note")),
    name, h("button", { class: "primary" }, t("save"))));
}

// ---------- home ----------

function notificationBanner() {
  const push = state.me.push;
  if (!push.configured || !("serviceWorker" in navigator)) return null;
  const standalone = matchMedia("(display-mode: standalone)").matches || navigator.standalone;
  const ios = /iPhone|iPad|iPod/.test(navigator.userAgent);
  if (ios && !standalone) {
    return h("div", { class: "banner" }, t("ios_banner"));
  }
  if (!("PushManager" in window) || Notification.permission === "granted" && localStorage.getItem("pushOn")) return null;
  if (Notification.permission === "denied") {
    return h("div", { class: "banner" }, t("push_blocked"));
  }
  return h("div", { class: "banner row" }, h("span", { class: "grow" }, t("push_ask")),
    h("button", { class: "primary", onclick: enablePush }, t("turn_on")));
}

async function enablePush() {
  try {
    const reg = await navigator.serviceWorker.ready;
    const perm = await Notification.requestPermission();
    if (perm !== "granted") return toast(t("push_not_allowed"));
    const key = Uint8Array.from(atob(state.me.push.public_key.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
    const sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
    await api("/api/push/subscribe", { method: "POST", body: sub.toJSON() });
    localStorage.setItem("pushOn", "1");
    const r = await api("/api/push/test", { method: "POST", body: {} });
    toast(r.sent ? t("push_on") : t("push_test_failed"));
    render();
  } catch (err) { toast(t("push_failed", err.message)); }
}

function deviceCard(d) {
  const maxCost = Math.max(0.01, ...d.week.map((w) => w.cost));
  return h("div", { class: "card stack" },
    h("div", { class: "row" },
      h("span", { class: `dot ${d.online ? "on" : ""}`, title: d.online ? t("online") : t("offline") }),
      h("strong", { class: "grow" }, t("persons_pc", d.person_name)),
      h("span", { class: "muted small" }, d.online ? t("online_now") : t("last_seen", ago(d.last_seen)))),
    d.last_question ? h("p", { class: "small" }, h("span", { class: "muted" }, t("last_asked", ago(d.last_question.created))),
      `“${d.last_question.title}”`) : h("p", { class: "muted small" }, t("no_questions")),
    h("div", { class: "row small muted" }, h("span", { class: "grow" }, t("today_cost", money(d.today_cost), money(d.daily_cap_usd))),
      h("span", {}, t("week_cost", money(d.week.reduce((a, w) => a + w.cost, 0))))),
    d.week.length ? h("div", { class: "bars", title: t("bars_title") },
      lastSevenDays().map((day) => {
        const w = d.week.find((x) => x.day === day) || { cost: 0, requests: 0 };
        return h("div", { style: `height:${Math.round((w.cost / maxCost) * 100)}%`, title: t("bar_title", day, money(w.cost), w.requests) });
      })) : null,
    h("div", { class: "row" },
      h("button", { class: "primary", onclick: () => connect(d) }, t("connect")),
      h("button", { onclick: () => fixIt(d) }, t("fix_it")),
      h("button", { onclick: () => deviceSettings(d) }, t("settings"))));
}

// ---------- fix it ----------

function selfTestView(d) {
  const st = d.report && d.report.self_test;
  if (!st) return [h("p", { class: "muted small" }, t("no_self_test"))];
  return [
    ...st.results.map((r) => h("div", { class: "row small" },
      h("span", { style: `color:var(--${r.ok ? "green" : "red"});font-weight:700`, title: r.ok ? t("check_ok") : t("check_failed") }, r.ok ? "✓" : "✗"),
      h("span", { class: "grow" }, h("strong", {}, r.check), r.detail ? ` · ${r.detail}` : ""))),
    h("p", { class: "muted small" }, t("checked_ago", ago(st.at)))];
}

function devicesView(d) {
  const dv = d.report && d.report.devices;
  if (!dv) return [h("p", { class: "muted small" }, t("no_devices_report"))];
  return [
    h("div", { class: "small" }, t("using_mic", dv.using_mic || t("not_known"))),
    h("div", { class: "small" }, t("using_speaker", dv.using_speaker || t("not_known"))),
    dv.version ? h("div", { class: "small" }, t("alo_version", dv.version)) : null,
    h("p", { class: "muted small" }, t("reported_ago", ago(dv.at)))];
}

function fixIt(d) {
  const results = h("div", { class: "stack" }, ...selfTestView(d));
  const devices = h("div", { class: "stack" }, ...devicesView(d));
  const status = h("p", { class: "muted small" });
  const send = async (name, text) => {
    try {
      const r = await api(`/api/devices/${d.id}/command`, { method: "POST", body: text === undefined ? { name } : { name, text } });
      toast(r.sent ? t("sent") : t("pc_offline"));
      return r.sent;
    } catch (err) { toast(err.message); return false; }
  };
  // The PC answers a self-test a few seconds later; look for the new result while this sheet is open.
  const runTest = async () => {
    const before = (d.report && d.report.self_test && d.report.self_test.at) || 0;
    if (!(await send("self_test"))) return;
    status.textContent = t("self_test_waiting");
    for (let i = 0; i < 15; i++) {
      await new Promise((r) => setTimeout(r, 3000));
      if ($("#sheet").hidden) return;
      let fresh;
      try { state.me = await api("/api/me"); fresh = family() && family().devices.find((x) => x.id === d.id); } catch { break; }
      if (fresh && fresh.report && fresh.report.self_test && fresh.report.self_test.at > before) {
        d = fresh;
        results.replaceChildren(...selfTestView(d)); devices.replaceChildren(...devicesView(d));
        break;
      }
    }
    status.textContent = "";
  };
  const say = h("input", { maxlength: 300, placeholder: t("say_placeholder") });
  openSheet(h("div", { class: "stack" },
    h("h2", {}, t("fix_it_title", d.person_name)),
    h("p", { class: "muted" }, t("fix_intro")),
    h("button", { onclick: () => send("restart") }, t("cmd_restart")),
    h("button", { onclick: () => send("find_mic") }, t("cmd_find_mic")),
    h("button", { onclick: () => send("update") }, t("cmd_update")),
    h("button", { onclick: runTest }, t("cmd_self_test")),
    h("form", { class: "stack", onsubmit: async (e) => {
        e.preventDefault();
        const text = say.value.trim();
        if (!text) return toast(t("say_empty"));
        if (await send("say", text)) say.value = "";
      } },
      h("label", {}, t("say_label")), say, h("button", { class: "primary" }, t("send"))),
    h("h3", {}, t("self_test_results")), results, status,
    h("h3", {}, t("pc_devices")), devices,
    h("button", { onclick: closeSheet }, t("done"))));
}

function renderHome() {
  const f = family();
  const alerts = state.events.filter((e) => !QUIET.includes(e.kind)).slice(0, 5);
  $("#main").replaceChildren(
    notificationBanner() || "",
    ...f.devices.map(deviceCard),
    h("button", { class: f.devices.length ? "" : "primary", onclick: addPc }, t("add_pc_button")),
    h("h2", {}, t("latest_alerts")),
    alerts.length ? h("div", { class: "card" }, alerts.map(eventRow)) : h("p", { class: "muted" }, t("nothing_yet_good")),
  );
}

function addPc() {
  const code = h("input", { class: "code", inputmode: "numeric", maxlength: 7, placeholder: "000000", autocomplete: "one-time-code", required: true });
  const name = h("input", { value: t("default_person_name"), required: true });
  openSheet(h("form", { class: "stack", onsubmit: async (e) => {
      e.preventDefault();
      try {
        await api(`/api/families/${state.familyId}/devices/claim`, { method: "POST", body: { code: code.value, person_name: name.value } });
        closeSheet(); toast(t("pc_added")); load();
      } catch (err) { toast(err.message); }
    } },
    h("h2", {}, t("add_pc")),
    h("p", { class: "muted" }, t("add_pc_intro")),
    code, h("label", {}, t("their_name_called")), name,
    h("button", { class: "primary" }, t("add_pc_submit")), h("button", { type: "button", onclick: closeSheet }, t("cancel"))));
  code.focus();
}

// Ask the PC, wait for the Yes, show the ID and this visit's password, and say when it's over.
async function connect(d) {
  const body = h("div", { class: "stack" });
  const close = h("button", { type: "button" }, t("cancel"));
  let id = 0, over = false;
  const show = (...rows) => body.replaceChildren(...rows);
  const again = h("button", { class: "primary", type: "button", onclick: () => { closeSheet(); connect(d); } }, t("help_try_again"));
  const end = async () => { over = true; closeSheet(); if (id) await api(`/api/help/${id}/end`, { method: "POST", body: {} }).catch(() => {}); };
  close.onclick = end;
  const remote = d.report && d.report.remote;
  if (!remote || !remote.available) {
    close.textContent = t("done"); close.onclick = closeSheet;
    return openSheet(h("div", { class: "stack" }, h("h2", {}, t("help_title", d.person_name)), h("p", {}, t("help_not_set_up")), close));
  }
  try { id = (await api(`/api/devices/${d.id}/connect`, { method: "POST", body: {} })).id; }
  catch (err) { return toast(err.code === "pc_offline" ? t("pc_offline") : err.message); }
  show(h("p", {}, t(remote.unattended ? "help_asking_open" : "help_asking", d.person_name)), h("div", { class: "waiting", role: "status" }, h("i", {}), h("i", {}), h("i", {})));
  openSheet(h("div", { class: "stack" }, h("h2", {}, t("help_title", d.person_name)), body, close));
  $("#sheet").onclick = null; // a tap outside must not lose the password or leave the PC open

  let was = "asking";
  while (!over) {
    let v;
    try { v = await api(`/api/help/${id}${was === "open" ? "?only-state=1" : ""}`); }
    catch (err) { if ([401, 403, 404].includes(err.status) || err.message === t("signed_out")) v = { state: "ended" }; else v = { state: was }; } // a blip: keep looking
    if (over) return;
    if (v.state !== was) {
      was = v.state;
      if (was === "open") {
        const copy = h("button", { type: "button", onclick: async () => { await navigator.clipboard.writeText(v.password); toast(t("password_copied")); } }, t("copy_password"));
        show(h("p", {}, t("help_open")),
          h("div", {}, h("div", { class: "muted small" }, t("rustdesk_id_is")), h("code", {}, v.rustdesk_id)),
          h("div", {}, h("div", { class: "muted small" }, t("help_password")), h("code", {}, v.password)),
          h("div", { class: "row" },
            h("a", { class: "btn primary", href: `rustdesk://connection/new/${encodeURIComponent(v.rustdesk_id)}` }, t("open_rustdesk")), copy),
          h("p", { class: "muted small" }, t("first_time_rustdesk")));
        close.textContent = t("help_finish");
      } else {
        const said = { declined: t("help_declined", d.person_name), no_answer: t("help_no_answer"), unavailable: t("help_not_set_up"), failed: t("help_failed"), ended: t("help_ended") };
        show(h("p", {}, said[was] || t("help_ended")), was === "unavailable" ? "" : again);
        close.textContent = t("done"); close.onclick = closeSheet;
        return;
      }
    }
    await new Promise((r) => setTimeout(r, was === "open" ? 5000 : 1500));
  }
}

function unattendedView(d) {
  const remote = d.report && d.report.remote;
  if (!remote || !remote.available) return null;
  const ask = async (on) => {
    try { await api(`/api/devices/${d.id}/unattended`, { method: "POST", body: { on } }); toast(t(on ? "unattended_sent" : "unattended_stopped")); }
    catch (err) { toast(err.code === "pc_offline" ? t("pc_offline") : err.message); }
  };
  return h("div", { class: "stack" }, h("h3", {}, t("unattended_h")), h("p", { class: "muted small" }, t(remote.unattended ? "unattended_on" : "unattended_off")),
    h("button", { type: "button", onclick: () => ask(!remote.unattended) }, t(remote.unattended ? "unattended_stop" : "unattended_ask")));
}

function deviceSettings(d) {
  const s = d.settings;
  const devs = d.report && d.report.devices;
  // Automatic plus the names the PC last listed (and the saved choice, even if it's unplugged now)
  const deviceSelect = (key, names) => {
    const cur = s[key] || "auto";
    const list = [...new Set([...(names || []), ...(cur !== "auto" ? [cur] : [])])];
    return h("select", { "data-key": key },
      h("option", { value: "auto", selected: cur === "auto" }, t("device_auto")),
      ...list.map((n) => h("option", { value: n, selected: n === cur }, n)));
  };
  const qh = s.quiet_hours && s.quiet_hours !== "off" ? s.quiet_hours.split("-") : null;
  const qFrom = h("input", { type: "time", value: qh ? qh[0] : "21:00" });
  const qTo = h("input", { type: "time", value: qh ? qh[1] : "07:00" });
  const qTimes = h("div", { class: "row", hidden: !qh },
    h("div", { class: "grow" }, h("label", {}, t("quiet_from")), qFrom),
    h("div", { class: "grow" }, h("label", {}, t("quiet_to")), qTo));
  const qMode = h("select", { onchange: () => { qTimes.hidden = qMode.value === "off"; } },
    h("option", { value: "off", selected: !qh }, t("quiet_off")),
    h("option", { value: "on", selected: !!qh }, t("quiet_on")));
  const toggle = (key, text) => h("label", { class: "toggle" }, h("input", { type: "checkbox", "data-key": key, checked: !!s[key] }), text);
  const number = (key, text, attrs) => [h("label", {}, text), h("input", { type: "number", "data-key": key, value: s[key], ...attrs })];
  const person = h("input", { value: d.person_name });
  const cap = h("input", { type: "number", min: 0.1, max: 50, step: "any", value: d.daily_cap_usd });
  const form = h("form", { class: "stack", onsubmit: async (e) => {
      e.preventDefault();
      const settings = {};
      for (const el of form.querySelectorAll("[data-key]")) settings[el.dataset.key] = el.type === "checkbox" ? el.checked : el.tagName === "SELECT" ? el.value : Number(el.value);
      settings.quiet_hours = qMode.value === "off" ? "off" : `${qFrom.value}-${qTo.value}`;
      try {
        await api(`/api/devices/${d.id}`, { method: "PATCH", body: { person_name: person.value, daily_cap_usd: Number(cap.value), settings } });
        closeSheet(); toast(d.online ? t("settings_saved_online") : t("settings_saved_offline")); load();
      } catch (err) { toast(err.message); }
    } },
    h("h2", {}, t("persons_helper", d.person_name)),
    h("label", {}, t("their_name")), person,
    toggle("scan_enabled", t("scan_enabled")),
    toggle("ask_before_acting", t("ask_before_acting")),
    toggle("voice_yes_for_low_risk", t("voice_yes")),
    toggle("wake_word", t("wake_word")),
    h("label", {}, t("alo_language")),
    h("select", { "data-key": "language" },
      ...[["en", t("lang_en")], ["zh", t("lang_zh")], ["auto", t("lang_auto")]]
        .map(([v, text]) => h("option", { value: v, selected: (s.language || "en") === v }, text))),
    toggle("share_questions", t("share_questions")),
    h("h3", {}, t("hearing_speaking")),
    ...number("speech_speed", t("speech_speed"), { min: 0.6, max: 1.4, step: 0.05 }),
    ...number("alo_volume", t("alo_volume"), { min: 0.3, max: 1.5, step: 0.05 }),
    ...number("sentence_gap", t("sentence_gap"), { min: 0, max: 1, step: 0.05 }),
    ...number("end_pause", t("end_pause"), { min: 0.5, max: 2, step: 0.1 }),
    toggle("chimes", t("chimes")),
    toggle("interrupt", t("interrupt")),
    toggle("auto_volume", t("auto_volume")),
    h("label", {}, t("help_key_label")),
    h("select", { "data-key": "help_key" },
      ...[["off", t("key_off")], ["rctrl", t("key_rctrl")], ["f9", t("key_f9")], ["f8", t("key_f8")], ["pause", t("key_pause")], ["media", t("key_media")]]
        .map(([v, text]) => h("option", { value: v, selected: (s.help_key || "rctrl") === v }, text))),
    h("label", {}, t("mic_label")), deviceSelect("mic_device", devs && devs.mics),
    h("label", {}, t("speaker_label")), deviceSelect("speaker_device", devs && devs.speakers),
    devs ? null : h("p", { class: "muted small" }, t("devices_note")),
    h("label", {}, t("quiet_hours")), qMode, qTimes,
    h("p", { class: "muted small" }, t("quiet_note")),
    toggle("night_quieter", t("night_quieter")),
    h("p", { class: "muted" }, t("change_on_pc")),
    h("h3", {}, t("looks_checks")),
    ...number("font_size", t("font_size"), { min: 14, max: 40 }),
    ...number("scan_interval_seconds", t("scan_interval"), { min: 20, max: 3600 }),
    h("label", {}, t("daily_cap")), cap,
    h("button", { class: "primary" }, t("save")),
    unattendedView(d),
    family().role === "owner" ? h("button", { type: "button", class: "danger", onclick: async () => {
      if (!confirm(t("confirm_disconnect", d.person_name))) return;
      try { await api(`/api/devices/${d.id}`, { method: "DELETE" }); closeSheet(); load(); } catch (err) { toast(err.message); }
    } }, t("disconnect_pc")) : null,
    h("button", { type: "button", onclick: closeSheet }, t("cancel")));
  openSheet(form);
}

// ---------- activity ----------

const QUIET = ["question", "device_added", "device_removed", "remote_viewed", "connect", "visit", "unattended", "passkey_added", "command", "history_cleared"];
const ICONS = { scam: "⚠️", alert: "🔔", help: "🙋", call_helper: "🙋", question: "💬", connect: "🖥️", cap: "💳",
  device_added: "➕", device_removed: "➖", remote_viewed: "🔑", summary: "📋", error: "❗",
  cap_warning: "💳", offline: "💤", self_test: "🩺", command: "🛠️", turned_off: "⏻", history_cleared: "🧹", safety_off: "🛡️", visit: "🖥️", unattended: "🖥️", passkey_added: "🔑" };

function eventRow(e) {
  return h("div", { class: `event ${e.id > state.lastRead && !QUIET.includes(e.kind) ? "unread" : ""} ${e.urgent ? "urgent" : ""}` },
    h("div", { class: "icon" }, ICONS[e.kind] || "🔔"),
    h("div", { class: "grow" },
      h("div", { class: "title" }, e.kind === "question" ? t("asked", e.person_name || t("they"), e.title) : e.title),
      e.message ? h("div", { class: "small", style: "white-space:pre-wrap" }, e.kind === "question" ? t("alo_said", e.message) : e.message) : null,
      h("div", { class: "muted small" }, ago(e.created))));
}

function renderActivity() {
  const show = state.filter || "all";
  const list = state.events.filter((e) => show === "all" || (show === "alerts" ? !QUIET.includes(e.kind) : e.kind === "question"));
  const pick = (v, text) => h("button", { class: show === v ? "primary" : "", onclick: () => { state.filter = v; render(); } }, text);
  $("#main").replaceChildren(
    h("div", { class: "row" }, pick("all", t("filter_all")), pick("alerts", t("filter_alerts")), pick("questions", t("filter_questions"))),
    list.length ? h("div", { class: "card" }, list.map(eventRow)) : h("p", { class: "muted" }, t("nothing_here")),
    family().role === "owner" && state.events.length ? h("button", { class: "danger", onclick: async () => {
      if (!confirm(t("confirm_clear"))) return;
      try { await api(`/api/families/${state.familyId}/events`, { method: "DELETE", body: {} }); load(); } catch (err) { toast(err.message); }
    } }, t("clear_history")) : null);
  const newest = state.events[0];
  if (newest && newest.id > state.lastRead) {
    api(`/api/families/${state.familyId}/events/read`, { method: "POST", body: { last_id: newest.id } })
      .then(() => { family().unread = 0; state.lastRead = newest.id; for (const b of document.querySelectorAll("#tabs .badge")) b.remove(); });
  }
}

// ---------- family ----------

function renderFamily() {
  const f = family(), owner = f.role === "owner", me = state.me.helper;
  const email = h("input", { type: "email", placeholder: t("invite_email_placeholder"), required: true });
  const myName = h("input", { value: me.name || "", placeholder: t("name_placeholder") });
  $("#main").replaceChildren(
    h("h2", {}, t("helpers")),
    h("div", { class: "card" }, f.members.map((m) => h("div", { class: "event" },
      h("div", { class: "icon" }, m.role === "owner" ? "⭐" : "👤"),
      h("div", { class: "grow" }, h("div", { class: "title" }, m.name || m.email, m.id === me.id ? t("you_suffix") : ""),
        h("div", { class: "muted small" }, `${m.email} · ${roleName(m.role)}`)),
      owner && m.id !== me.id ? h("div", { class: "row" },
        m.role !== "owner" ? h("button", { onclick: async () => { try { await api(`/api/families/${f.id}/members/${m.id}/owner`, { method: "POST", body: {} }); load(); } catch (err) { toast(err.message); } } }, t("make_owner")) : null,
        h("button", { class: "danger", onclick: async () => {
          if (!confirm(t("confirm_remove", m.name || m.email))) return;
          try { await api(`/api/families/${f.id}/members/${m.id}`, { method: "DELETE" }); load(); } catch (err) { toast(err.message); }
        } }, t("remove"))) : null)),
      f.invites.map((e) => h("div", { class: "event" }, h("div", { class: "icon" }, "✉️"),
        h("div", { class: "grow" }, h("div", {}, e), h("div", { class: "muted small" }, t("invited_note"))),
        owner ? h("button", { onclick: async () => { await api(`/api/families/${f.id}/invites/${encodeURIComponent(e)}`, { method: "DELETE" }); load(); } }, t("cancel")) : null))),
    owner ? h("form", { class: "card stack", onsubmit: async (e) => {
        e.preventDefault();
        try { const r = await api(`/api/families/${f.id}/invites`, { method: "POST", body: { email: email.value } });
          toast(r.added ? t("member_added") : t("invite_sent")); load(); } catch (err) { toast(err.message); }
      } }, h("strong", {}, t("add_helper")),
      h("p", { class: "muted small" }, t("add_helper_note")), email,
      h("button", { class: "primary" }, t("invite"))) : null,
    h("h2", {}, t("you")),
    h("form", { class: "card stack", onsubmit: async (e) => {
        e.preventDefault(); await api("/api/me", { method: "PATCH", body: { name: myName.value } }); toast(t("saved")); load();
      } }, h("label", {}, t("your_name")), myName, h("button", {}, t("save")),
      h("p", { class: "muted small" }, t("signed_in_as", me.email))),
    h("div", { class: "card stack" }, h("p", { class: "muted small" }, t(me.passkey ? "passkey_add_note" : "passkey_why")),
      h("button", { onclick: async () => { if (await passkeyStep("add")) load(); } }, t(me.passkey ? "passkey_add" : "passkey_title"))),
    h("div", { class: "row" },
      state.me.push.configured && "PushManager" in window ? h("button", { onclick: enablePush }, t("test_notifications")) : null,
      h("button", { onclick: async () => { await api("/api/auth/logout", { method: "POST", body: {} }); location.reload(); } }, t("sign_out")),
      h("button", { onclick: async () => {
        const name = prompt(t("new_group_prompt"));
        if (name) { const r = await api("/api/families", { method: "POST", body: { name } }); state.familyId = r.id; load(); }
      } }, t("new_group"))));
}

// ---------- start ----------

state.lang = pickLang();
applyLang();
for (const b of document.querySelectorAll("#lang button")) {
  b.addEventListener("click", () => setLang(b.dataset.lang));
}
for (const b of document.querySelectorAll("#tabs button")) {
  b.addEventListener("click", () => { state.tab = b.dataset.tab; render(); window.scrollTo(0, 0); });
}
if ("serviceWorker" in navigator) {
  // Some embedded browsers refuse service workers; the app works without one (no push alerts there).
  navigator.serviceWorker.register("sw.js", { scope: "/app/" }).catch((e) => console.info("no service worker here:", e.message));
  navigator.serviceWorker.addEventListener("message", (e) => { if (e.data?.type === "refresh") load(); });
}
document.addEventListener("visibilitychange", () => { if (!document.hidden && state.me) load(); });
setInterval(() => { if (!document.hidden && state.me && $("#sheet").hidden) load(); }, 20000);
load().then(() => { if (state.me && family()) askName(); });
