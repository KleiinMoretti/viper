import { useEffect, useMemo, useRef, useState } from "react";
import viperLogo from "./assets/viper-logo.jpg";

export type StepState = "todo" | "now" | "waiting" | "done" | "skipped" | "failed";
export type TabId = "play" | "marketplace" | "installed" | "create" | "upload";

const REPO_URL = "https://github.com/viper-community/viper";
const DISCORD_URL = "https://discord.gg/4hbkVNgXy";
const SITE_URL = "https://gtaviper.net";
const MODS_SITE_URL = "https://bit.ly/viper-mods";
const CREATE_MOD_PROMPT = `Read the VIper repo (${REPO_URL}) and mod development skill (.agents/skills/viper-modding/SKILL.md) and build a mod that ...`;

export interface StepItem {
  name: string;
  state: StepState;
}

export interface SwitchOffer {
  prefix: string;
  link: string;
}

export interface AuthorInfo {
  name: string;
  socials?: Record<string, string>;
}

export interface StoreModItem {
  id: string;
  name: string;
  version: string;
  author: AuthorInfo | string;
  description: string;
  file: string;
  size: number;
  url?: string;
  sha256?: string;
  uiUrl?: string | null;
  thumbnailUrl?: string | null;
  source: string;
  license: string;
  minViperVersion?: string | null;
  installed: string | null;
  compatible: boolean;
}

export interface InstalledModItem {
  name: string;
  displayName: string;
  file: string;
  size: number;
  enabled: boolean;
  storeId: string | null;
  storeVersion: string | null;
  latestVersion: string | null;
  hasUpdate: boolean;
  configText: string;
  customUiHtml: string | null;
}

export interface RuntimeItem {
  id: string;
  name: string;
  kind: "victory" | "custom";
  value: string;
}

export interface UpdateAvailable {
  version: string;
  notes: string;
}

export interface LauncherState {
  version: string;
  steps: StepItem[];
  progress: number;
  status: string;
  choosing: boolean;
  waitingForGame?: boolean;
  failed: boolean;
  updateAvailable: UpdateAvailable | null;
  selectedRuntime: string | null;
  runtimes: RuntimeItem[];
  betaEnabled: boolean;
  betaVisible: boolean;
  switchOffer: SwitchOffer | null;
  gameDir: string | null;
  storeMods: StoreModItem[];
  storeLoading: boolean;
  storeError: string | null;
  storeBusyId: string | null;
  installedMods: InstalledModItem[];
  suggestionSubmitting?: boolean;
  suggestionResult?: string | null;
  suggestionError?: string | null;
  toast: string | null;
}

declare global {
  interface Window {
    ipc?: { postMessage: (msg: string) => void };
    __viperUpdate?: (state: LauncherState) => void;
    __viperFilePicked?: (target: string, path: string) => void;
    __VIPER_STATE__?: LauncherState;
  }
}

const DEMO_CUSTOM_UI = `<!doctype html>
<html>
<head>
<style>
  body { margin: 0; font-family: "Segoe UI", system-ui, sans-serif; background: transparent; color: #f4f6fb; font-size: 13px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .box { background: rgba(255,255,255,0.04); border: 1px solid rgba(255,255,255,0.09); border-radius: 10px; padding: 12px; }
  .label { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: #8c96b3; margin-bottom: 6px; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  select, input[type=text] { background: rgba(10,12,19,0.8); border: 1px solid rgba(255,255,255,0.14); color: #fff; border-radius: 7px; padding: 6px 8px; width: 100%; font-size: 12.5px; }
  button { margin-top: 10px; background: linear-gradient(135deg, #ff3e8a, #ff9a44); color: #fff; border: none; border-radius: 8px; padding: 7px 14px; font-weight: 600; cursor: pointer; }
  .hint { color: #9aa4bf; font-size: 12px; margin-top: 8px; }
</style>
</head>
<body>
  <div class="grid">
    <div class="box">
      <div class="label">Menu Hotkey</div>
      <input type="text" id="hk" value="F4" />
    </div>
    <div class="box">
      <div class="label">Default Spawn Vehicle</div>
      <select id="veh">
        <option value="">Nearest vehicle</option>
        <option value="Banshee">Bravado Banshee</option>
        <option value="Infernus">Pegassi Infernus</option>
        <option value="Comet">Pfister Comet</option>
      </select>
    </div>
  </div>
  <div class="hint">Mods can ship a <code>&lt;mod&gt;.ui.html</code> file to render their own custom settings interface here and save directly to <code>mods/&lt;mod&gt;.toml</code>.</div>
  <button onclick="window.parent.postMessage({type:'viper_mod_save', config:'[keys]\\nmenu = \\"' + document.getElementById('hk').value + '\\"\\n[mod]\\nvehicle = \\"' + document.getElementById('veh').value + '\\"\\n'}, '*')">Apply Trainer Settings</button>
</body>
</html>`;

const DEMO_STATE: LauncherState = {
  version: "0.2.0",
  steps: [
    { name: "Checking for updates", state: "done" },
    { name: "Finding your game", state: "done" },
    { name: "Adding your mods", state: "todo" },
    { name: "Downloading default emulator", state: "todo" },
    { name: "Preparing shaders (first start only)", state: "todo" },
    { name: "Starting the game", state: "todo" },
  ],
  progress: 40,
  status: "Ready: game_scarlett_master.exe\nController connected. Press Play when ready.",
  choosing: true,
  failed: false,
  updateAvailable: {
    version: "0.2.1",
    notes: "Launcher UI refresh, custom VIctory runtimes, and performance fixes.",
  },
  selectedRuntime: null,
  runtimes: [],
  betaEnabled: false,
  betaVisible: true,
  switchOffer: null,
  gameDir: null,
  storeLoading: false,
  storeError: null,
  storeBusyId: null,
  toast: null,
  storeMods: [
    {
      id: "default-mod",
      name: "Default Mod",
      version: "0.2.0",
      author: {
        name: "VIper",
        socials: {
          github: "https://github.com/viper-community/viper",
          discord: "https://discord.gg/4hbkVNgXy",
        },
      },
      description: "In-game F4 trainer menu: spawn vehicles, weapons, teleport, weather, time, and World toggles.",
      file: "viper_trainer.dll",
      size: 365568,
      thumbnailUrl: viperLogo,
      source: "https://github.com/viper-community/viper/tree/main/mods/examples/trainer",
      license: "GPL-3.0-or-later",
      installed: "0.2.0",
      compatible: true,
    },
    {
      id: "everyone-is-mandy",
      name: "Everyone Is Mandy",
      version: "0.1.0",
      author: {
        name: "MandyWave",
        socials: { discord: "https://discord.gg/4hbkVNgXy" },
      },
      description: "Turns every pedestrian in the world into Mandy.",
      file: "viper_everyone_is_mandy.dll",
      size: 327680,
      thumbnailUrl: "https://viper-marketplace.viper-mods.workers.dev/thumbnails/everyone-is-mandy.jpg",
      source: "https://github.com/viper-community/viper",
      license: "GPL-3.0-or-later",
      installed: null,
      compatible: true,
    },
    {
      id: "spotify-fm",
      name: "Spotify FM",
      version: "0.1.0",
      author: {
        name: "deidarazika",
        socials: { discord: "https://discord.gg/4hbkVNgXy" },
      },
      description: "Stream your Spotify playlists directly through the in-game car radio wheel.",
      file: "viper_spotify_radio.dll",
      size: 279040,
      thumbnailUrl: "https://viper-marketplace.viper-mods.workers.dev/thumbnails/spotify-fm.jpeg",
      source: "https://github.com/viper-community/viper/tree/main/mods/examples/spotify-radio",
      license: "GPL-3.0-or-later",
      installed: null,
      compatible: true,
    },
    {
      id: "first-person-toggle",
      name: "First Person Toggle",
      version: "0.1.0",
      author: {
        name: "ViceDrift99",
        socials: { discord: "https://discord.gg/4hbkVNgXy" },
      },
      description: "Switch seamlessly between third-person and true first-person camera on foot and in vehicles.",
      file: "viper_first_person_toggle.dll",
      size: 285184,
      thumbnailUrl: "https://viper-marketplace.viper-mods.workers.dev/thumbnails/first-person-toggle.jpeg",
      source: "https://github.com/viper-community/viper/tree/main/mods/examples/first-person-toggle",
      license: "GPL-3.0-or-later",
      installed: null,
      compatible: true,
    },
    {
      id: "criminal-profile-selector",
      name: "Criminal Profile Selector",
      version: "0.1.0",
      author: {
        name: "NeonHeist",
        socials: { discord: "https://discord.gg/4hbkVNgXy" },
      },
      description: "Choose and customize your criminal reputation profile and behavior presets.",
      file: "viper_criminal_profile_selector.dll",
      size: 287232,
      thumbnailUrl: "https://viper-marketplace.viper-mods.workers.dev/thumbnails/criminal-profile-selector.jpeg",
      source: "https://github.com/viper-community/viper/tree/main/mods/examples/criminal-profile-selector",
      license: "GPL-3.0-or-later",
      installed: null,
      compatible: true,
    },
    {
      id: "unlimited-weapons",
      name: "Unlimited Weapons",
      version: "0.1.0",
      author: {
        name: "AmmoBandit",
        socials: { discord: "https://discord.gg/4hbkVNgXy" },
      },
      description: "Carry every weapon in the wheel with unlimited ammo and instant loadout switching.",
      file: "viper_unlimited_weapons.dll",
      size: 300544,
      thumbnailUrl: "https://viper-marketplace.viper-mods.workers.dev/thumbnails/unlimited-weapons.jpeg",
      source: "https://github.com/viper-community/viper/tree/main/mods/examples/unlimited-weapons",
      license: "GPL-3.0-or-later",
      installed: null,
      compatible: true,
    },
    {
      id: "unlock-map",
      name: "Unlock Map",
      version: "0.1.0",
      author: {
        name: "LeonidaScout",
        socials: { discord: "https://discord.gg/4hbkVNgXy" },
      },
      description: "Reveal and unlock the entire State of Leonida map with all regions and landmarks visible.",
      file: "viper_unlock_map.dll",
      size: 304128,
      thumbnailUrl: "https://viper-marketplace.viper-mods.workers.dev/thumbnails/unlock-map.jpeg",
      source: "https://github.com/viper-community/viper/tree/main/mods/examples/unlock-map",
      license: "GPL-3.0-or-later",
      installed: null,
      compatible: true,
    },
  ],
  installedMods: [
    {
      name: "viper_trainer",
      displayName: "Default Mod",
      file: "viper_trainer.dll",
      size: 365568,
      enabled: true,
      storeId: "default-mod",
      storeVersion: "0.2.0",
      latestVersion: "0.2.0",
      hasUpdate: false,
      configText: "[keys]\nmenu = \"F4\"\n\n[mod]\nammo = 250\n",
      customUiHtml: DEMO_CUSTOM_UI,
    },
    {
      name: "viper_character_swap",
      displayName: "Character Swap",
      file: "viper_character_swap.dll",
      size: 327680,
      enabled: true,
      storeId: "character-swap",
      storeVersion: "0.1.0",
      latestVersion: "0.2.0",
      hasUpdate: true,
      configText: "[keys]\nmenu = \"F8\"\n\n[mod]\nenabled = false\nfrom = \"*-jason\"\nto = \"mandy\"\nmodel_outfit = \"default\"\n",
      customUiHtml: null,
    },
  ],
};

function send(payload: Record<string, unknown>) {
  window.ipc?.postMessage(JSON.stringify(payload));
}

function normalizeAuthor(author: AuthorInfo | string): { name: string; socials: [string, string][] } {
  if (typeof author === "string") {
    return { name: author, socials: [] };
  }
  const socials = Object.entries(author.socials ?? {}).filter(
    ([, url]) => typeof url === "string" && url.trim().length > 0
  );
  return { name: author.name || "Unknown", socials };
}

function formatSocialLabel(key: string): string {
  const map: Record<string, string> = {
    github: "GitHub",
    discord: "Discord",
    x: "X",
    twitter: "X",
    youtube: "YouTube",
    twitch: "Twitch",
    website: "Website",
  };
  return map[key.toLowerCase()] ?? key;
}

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${Math.max(1, Math.ceil(bytes / 1024))} KB`;
}

function isComingSoon(m: StoreModItem): boolean {
  return /-soon$/i.test(m.version || "") || (m.license || "").trim().toLowerCase() === "coming soon";
}

interface ParsedEntry {
  section: string;
  key: string;
  value: string;
  kind: "bool" | "string";
}

function parseSimpleToml(text: string): ParsedEntry[] {
  const out: ParsedEntry[] = [];
  let section = "mod";
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    if (line.startsWith("[") && line.endsWith("]")) {
      section = line.slice(1, -1).trim();
      continue;
    }
    const eq = line.indexOf("=");
    if (eq <= 0) continue;
    const key = line.slice(0, eq).trim();
    let val = line.slice(eq + 1).trim();
    if (val === "true" || val === "false") {
      out.push({ section, key, value: val, kind: "bool" });
    } else {
      if ((val.startsWith('"') && val.endsWith('"')) || (val.startsWith("'") && val.endsWith("'"))) {
        val = val.slice(1, -1);
      }
      out.push({ section, key, value: val, kind: "string" });
    }
  }
  return out;
}

function serializeSimpleToml(entries: ParsedEntry[]): string {
  const bySection = new Map<string, ParsedEntry[]>();
  for (const e of entries) {
    const list = bySection.get(e.section) ?? [];
    list.push(e);
    bySection.set(e.section, list);
  }
  const lines: string[] = [];
  for (const [sec, items] of bySection) {
    lines.push(`[${sec}]`);
    for (const it of items) {
      if (it.kind === "bool" || /^-?\d+(\.\d+)?$/.test(it.value)) {
        lines.push(`${it.key} = ${it.value}`);
      } else {
        const escaped = it.value.replace(/\\/g, "\\\\").replace(/"/g, '\\"');
        lines.push(`${it.key} = "${escaped}"`);
      }
    }
    lines.push("");
  }
  return lines.join("\n");
}

function modMonogram(name: string): string {
  const words = name.trim().split(/[\s_-]+/).filter(Boolean);
  if (words.length >= 2) return (words[0][0] + words[1][0]).toUpperCase();
  return name.slice(0, 2).toUpperCase() || "VM";
}

function injectViperModApi(html: string, modName: string): string {
  const safeName = JSON.stringify(modName).replace(/</g, "\\u003c");
  const shim = `<script>(function(){
  if (window.viperMod) return;
  let currentConfig = null;
  const listeners = [];
  const waiters = [];
  function parseToml(text) {
    const out = {};
    let sec = "mod";
    for (const raw of String(text || "").split(/\\r?\\n/)) {
      const line = raw.trim();
      if (!line || line.startsWith("#")) continue;
      if (line.startsWith("[") && line.endsWith("]")) {
        sec = line.slice(1, -1).trim();
        if (!out[sec]) out[sec] = {};
        continue;
      }
      const eq = line.indexOf("=");
      if (eq <= 0) continue;
      const k = line.slice(0, eq).trim();
      let v = line.slice(eq + 1).trim();
      if (!out[sec]) out[sec] = {};
      if (v === "true" || v === "false") {
        out[sec][k] = v === "true";
      } else if (/^-?\\d+(\\.\\d+)?$/.test(v)) {
        out[sec][k] = Number(v);
      } else {
        if ((v.startsWith('"') && v.endsWith('"')) || (v.startsWith("'") && v.endsWith("'"))) {
          v = v.slice(1, -1).replace(/\\\\"/g, '"').replace(/\\\\\\\\/g, "\\\\");
        }
        out[sec][k] = v;
      }
    }
    return out;
  }
  function serializeToml(obj) {
    const lines = [];
    for (const [sec, entries] of Object.entries(obj || {})) {
      if (!entries || typeof entries !== "object") continue;
      const keys = Object.keys(entries).filter((k) => entries[k] !== undefined && entries[k] !== null);
      if (keys.length === 0) continue;
      lines.push("[" + sec + "]");
      for (const k of keys) {
        const val = entries[k];
        if (typeof val === "boolean" || typeof val === "number") {
          lines.push(k + " = " + String(val));
        } else {
          const esc = String(val).replace(/\\\\/g, "\\\\\\\\").replace(/"/g, '\\\\"');
          lines.push(k + ' = "' + esc + '"');
        }
      }
      lines.push("");
    }
    return lines.join("\\n");
  }
  window.addEventListener("message", function(e) {
    if (e.data && e.data.type === "viper_mod_config" && typeof e.data.config === "string") {
      currentConfig = e.data.config;
      const parsed = parseToml(currentConfig);
      while (waiters.length) {
        const resolve = waiters.shift();
        try { resolve(currentConfig); } catch (_) {}
      }
      for (const fn of listeners) {
        try { fn(currentConfig, parsed); } catch (_) {}
      }
    }
  });
  window.viperMod = {
    name: ${safeName},
    getConfig: function() {
      if (currentConfig !== null) return Promise.resolve(currentConfig);
      return new Promise(function(resolve) {
        waiters.push(resolve);
        window.parent.postMessage({ type: "viper_mod_get_config" }, "*");
      });
    },
    getParsed: function() {
      return window.viperMod.getConfig().then(parseToml);
    },
    save: function(tomlString) {
      currentConfig = String(tomlString || "");
      window.parent.postMessage({ type: "viper_mod_save", config: currentConfig }, "*");
    },
    saveParsed: function(obj) {
      window.viperMod.save(serializeToml(obj));
    },
    onConfig: function(fn) {
      if (typeof fn !== "function") return;
      listeners.push(fn);
      if (currentConfig !== null) {
        try { fn(currentConfig, parseToml(currentConfig)); } catch (_) {}
      } else {
        window.parent.postMessage({ type: "viper_mod_get_config" }, "*");
      }
    }
  };
})();</script>`;
  if (/<head[^>]*>/i.test(html)) {
    return html.replace(/<head[^>]*>/i, (m) => `${m}\n${shim}`);
  }
  return `${shim}\n${html}`;
}

function StepIcon({ state }: { state: StepState }) {
  if (state === "done") {
    return (
      <span className="step-icon done" aria-label="Done">
        <svg viewBox="0 0 16 16" width="12" height="12" fill="none">
          <path d="M3.2 8.4L6.4 11.6L12.8 4.8" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      </span>
    );
  }
  if (state === "now") {
    return (
      <span className="step-icon now" aria-label="In progress">
        <span className="pulse-dot" />
      </span>
    );
  }
  if (state === "waiting") {
    return (
      <span className="step-icon waiting" aria-label="Action needed">
        <span className="waiting-dot" />
      </span>
    );
  }
  if (state === "failed") {
    return (
      <span className="step-icon failed" aria-label="Failed">
        <svg viewBox="0 0 16 16" width="11" height="11" fill="none">
          <path d="M4 4L12 12M12 4L4 12" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" />
        </svg>
      </span>
    );
  }
  if (state === "skipped") {
    return (
      <span className="step-icon skipped" aria-label="Skipped">
        <span className="skip-dash" />
      </span>
    );
  }
  return <span className="step-icon todo" aria-label="Pending" />;
}

function baseFileName(filePath: string): string {
  const parts = filePath.split(/[\\/]/);
  return parts[parts.length - 1] || filePath;
}

interface FilePickerFieldProps {
  label: string;
  target: string;
  accept: string;
  emptyLabel: string;
  hint: string;
  value: string;
  isNative: boolean;
  onChange: (value: string) => void;
}

function FilePickerField({
  label,
  target,
  accept,
  emptyLabel,
  hint,
  value,
  isNative,
  onChange,
}: FilePickerFieldProps) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  const triggerPick = () => {
    if (isNative) {
      send({ type: "pick_file", target });
    } else {
      inputRef.current?.click();
    }
  };

  return (
    <div className="modal-field">
      <label>{label}</label>
      {!isNative && (
        <input
          ref={inputRef}
          type="file"
          accept={accept}
          style={{ display: "none" }}
          onChange={(e) => {
            const file = e.target.files?.[0];
            if (file) onChange(file.name);
            e.target.value = "";
          }}
        />
      )}
      <div
        className={`file-picker ${value ? "has-file" : ""}`}
        role="button"
        tabIndex={0}
        title={value || emptyLabel}
        onClick={triggerPick}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            triggerPick();
          }
        }}
      >
        <span className="file-picker-icon" aria-hidden="true">
          <svg viewBox="0 0 16 16" width="16" height="16" fill="none">
            <path
              d="M8 10.5V3M8 3L5.2 5.8M8 3L10.8 5.8M3 11.5V12.5C3 13 3.4 13.5 4 13.5H12C12.6 13.5 13 13 13 12.5V11.5"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        </span>
        <div className="file-picker-text">
          <span className="file-picker-name">
            {value ? baseFileName(value) : emptyLabel}
          </span>
          <span className="file-picker-sub">{value ? "Click to replace" : hint}</span>
        </div>
        <div className="file-picker-actions" onClick={(e) => e.stopPropagation()}>
          <button type="button" className="btn-ghost btn-xs" onClick={triggerPick}>
            {value ? "Change" : "Browse"}
          </button>
          {value && (
            <button
              type="button"
              className="file-picker-clear"
              aria-label={`Clear ${label}`}
              onClick={() => onChange("")}
            >
              ×
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

export default function App() {
  const isNative = typeof window !== "undefined" && Boolean(window.ipc);
  const [state, setState] = useState<LauncherState>(() => window.__VIPER_STATE__ ?? DEMO_STATE);
  const [tab, setTab] = useState<TabId>("play");
  const [drawerOpen, setDrawerOpen] = useState(true);
  const [search, setSearch] = useState("");
  const [inspectStoreId, setInspectStoreId] = useState<string | null>(null);
  const [selectedMod, setSelectedMod] = useState<string | null>(null);
  const [rawMode, setRawMode] = useState(false);
  const [draftConfig, setDraftConfig] = useState("");
  const [draftEntries, setDraftEntries] = useState<ParsedEntry[]>([]);
  const [savedNotice, setSavedNotice] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [addModal, setAddModal] = useState<null | "victory" | "custom">(null);
  const [rtName, setRtName] = useState("");
  const [rtValue, setRtValue] = useState("");
  const [sugName, setSugName] = useState("");
  const [sugVersion, setSugVersion] = useState("0.1.0");
  const [sugDesc, setSugDesc] = useState("");
  const [sugAuthor, setSugAuthor] = useState("");
  const [sugGithub, setSugGithub] = useState("");
  const [sugDiscord, setSugDiscord] = useState("");
  const [sugX, setSugX] = useState("");
  const [sugWebsite, setSugWebsite] = useState("");
  const [sugVideo, setSugVideo] = useState("");
  const [sugSource, setSugSource] = useState("");
  const [sugDll, setSugDll] = useState("");
  const [sugUi, setSugUi] = useState("");
  const [sugThumb, setSugThumb] = useState("");
  const [updating, setUpdating] = useState(false);
  const [highlightGameDir, setHighlightGameDir] = useState(false);
  const gameDirBtnRef = useRef<HTMLButtonElement | null>(null);
  const highlightTimerRef = useRef<number | null>(null);
  const iframeRef = useRef<HTMLIFrameElement | null>(null);

  const requireGameDir = () => {
    setInspectStoreId(null);
    setDrawerOpen(true);
    setHighlightGameDir(false);
    window.requestAnimationFrame(() => {
      setHighlightGameDir(true);
      gameDirBtnRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
      gameDirBtnRef.current?.focus();
    });
    if (highlightTimerRef.current) {
      window.clearTimeout(highlightTimerRef.current);
    }
    highlightTimerRef.current = window.setTimeout(() => {
      setHighlightGameDir(false);
    }, 1900);
  };

  const copyText = (key: string, text: string) => {
    navigator.clipboard?.writeText(text).catch(() => {});
    setCopiedKey(key);
    setTimeout(() => setCopiedKey((cur) => (cur === key ? null : cur)), 2000);
  };

  useEffect(() => {
    window.__viperUpdate = (next: LauncherState) => {
      setState(next);
    };
    window.__viperFilePicked = (target: string, path: string) => {
      if (target === "suggestion_dll") setSugDll(path);
      else if (target === "suggestion_ui") setSugUi(path);
      else if (target === "suggestion_thumb") setSugThumb(path);
      else if (target === "victory_exe") setRtValue(path);
    };
    send({ type: "ready" });
    return () => {
      delete window.__viperUpdate;
      delete window.__viperFilePicked;
    };
  }, []);

  // Currently open mod settings page on the Mod Settings tab (null = show poster grid).
  const activeMod = useMemo(() => {
    if (!selectedMod) return null;
    return state.installedMods.find((m) => m.name === selectedMod) ?? null;
  }, [state.installedMods, selectedMod]);

  useEffect(() => {
    if (activeMod) {
      setDraftConfig(activeMod.configText);
      setDraftEntries(parseSimpleToml(activeMod.configText));
      setRawMode(false);
      setSavedNotice(null);
    }
  }, [activeMod?.name, activeMod?.configText]);

  // Push updated config to an already-loaded custom UI iframe whenever it changes.
  useEffect(() => {
    if (!activeMod?.customUiHtml) return;
    iframeRef.current?.contentWindow?.postMessage(
      { type: "viper_mod_config", name: activeMod.name, config: activeMod.configText },
      "*"
    );
  }, [activeMod?.name, activeMod?.configText, activeMod?.customUiHtml]);

  // Listen for postMessage from sandboxed mod custom UI iframes.
  useEffect(() => {
    const onMessage = (e: MessageEvent) => {
      if (!activeMod) return;
      const data = e.data;
      if (!data || typeof data !== "object") return;
      if (data.type === "viper_mod_save" && typeof data.config === "string") {
        handleSaveModConfig(activeMod.name, data.config);
      } else if (data.type === "viper_mod_get_config") {
        iframeRef.current?.contentWindow?.postMessage(
          { type: "viper_mod_config", name: activeMod.name, config: activeMod.configText },
          "*"
        );
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [activeMod]);

  const handleOpenTab = (next: TabId) => {
    setTab(next);
    if (next === "marketplace" && isNative && state.storeMods.length === 0 && !state.storeLoading) {
      send({ type: "store_refresh" });
    }
    if (next === "installed") {
      setSelectedMod(null);
      if (isNative) {
        send({ type: "mods_refresh" });
        if (state.storeMods.length === 0 && !state.storeLoading) {
          send({ type: "store_refresh" });
        }
      }
    }
  };

  const handlePlay = () => {
    if (isNative) {
      send({ type: "play" });
    } else {
      setState((s) => ({
        ...s,
        choosing: false,
        waitingForGame: true,
        progress: 20,
        status: "Game executable not found in this folder. Choose your game .exe file to continue.",
        steps: s.steps.map((st, i) => ({
          ...st,
          state: i === 0 ? "done" : i === 1 ? "waiting" : "todo",
        })),
      }));
    }
  };

  const handlePickGameExe = () => {
    if (isNative) {
      send({ type: "pick_game_exe" });
    } else {
      setState((s) => ({
        ...s,
        gameDir: "C:\\Games\\GTA6",
        waitingForGame: false,
        progress: s.waitingForGame ? 100 : s.progress,
        status: s.waitingForGame ? "Starting the game..." : "Ready: game_scarlett_master.exe",
        steps: s.waitingForGame
          ? s.steps.map((st, i) => ({ ...st, state: i < 5 ? "done" : "now" }))
          : s.steps,
        toast: "Selected game: game_scarlett_master.exe",
      }));
    }
  };

  useEffect(() => {
    if (state.failed || state.choosing) {
      setUpdating(false);
    }
  }, [state.failed, state.choosing]);

  const handleUpdateAndPlay = () => {
    setUpdating(true);
    if (isNative) {
      send({ type: "update_and_play" });
    } else {
      setState((s) => ({
        ...s,
        choosing: false,
        progress: 25,
        status: `Downloading VIper v${s.updateAvailable?.version ?? ""}...`,
        steps: s.steps.map((st, i) => ({ ...st, state: i === 0 ? "now" : "todo" })),
      }));
    }
  };

  const handleUpdateOnly = () => {
    setUpdating(true);
    if (isNative) {
      send({ type: "update_only" });
    } else {
      setState((s) => ({
        ...s,
        choosing: false,
        progress: 25,
        status: `Updating VIper to v${s.updateAvailable?.version ?? "latest"} (without launching game)...`,
        steps: s.steps.map((st, i) => ({ ...st, state: i === 0 ? "now" : "todo" })),
      }));
    }
  };

  const handleNoMods = () => {
    if (isNative) {
      send({ type: "no_mods" });
    } else {
      setState((s) => ({
        ...s,
        choosing: false,
        progress: 100,
        status: "Starting without mods...",
        steps: s.steps.map((st, i) => ({
          ...st,
          state: i === 2 ? "skipped" : i < 4 ? "done" : "now",
        })),
      }));
    }
  };

  const handleToggleBeta = () => {
    const next = !state.betaEnabled;
    setState((s) => ({ ...s, betaEnabled: next }));
    if (isNative) {
      send({ type: "toggle_beta", enabled: next });
    }
  };

  const handleRuntimeChange = (value: string) => {
    if (value === "__add_victory__") {
      setRtName("");
      setRtValue("");
      setAddModal("victory");
      return;
    }
    if (value === "__add_custom__") {
      setRtName("");
      setRtValue("");
      setAddModal("custom");
      return;
    }
    const id = value === "__builtin__" ? null : value;
    setState((s) => ({ ...s, selectedRuntime: id }));
    if (isNative) {
      send({ type: "select_runtime", id });
    }
  };

  const handleSubmitRuntime = () => {
    if (!addModal) return;
    const name = rtName.trim();
    const value = rtValue.trim();
    if (!name || !value) return;
    const kind = addModal;
    if (isNative) {
      send({ type: "add_runtime", kind, name, value });
    } else {
      const id = `${kind}-${Date.now()}`;
      setState((s) => ({
        ...s,
        runtimes: [...s.runtimes, { id, name, kind, value }],
        selectedRuntime: id,
        toast: `Added ${name}`,
      }));
    }
    setAddModal(null);
  };

  const handleStoreInstall = (id: string) => {
    if (!state.gameDir) {
      requireGameDir();
      return;
    }
    if (isNative) {
      send({ type: "store_install", id });
    } else {
      setState((s) => ({
        ...s,
        storeMods: s.storeMods.map((m) => (m.id === id ? { ...m, installed: m.version } : m)),
        toast: `Installed ${id}`,
      }));
    }
  };

  const handleStoreRemove = (id: string) => {
    if (!state.gameDir) {
      requireGameDir();
      return;
    }
    if (isNative) {
      send({ type: "store_remove", id });
    } else {
      setState((s) => ({
        ...s,
        storeMods: s.storeMods.map((m) => (m.id === id ? { ...m, installed: null } : m)),
        toast: `Removed ${id}`,
      }));
    }
  };

  const handleOpenModsFolder = () => {
    if (!state.gameDir) {
      requireGameDir();
      return;
    }
    send({ type: "mods_folder" });
  };

  const handleUpgradeAll = () => {
    if (!state.gameDir) {
      requireGameDir();
      return;
    }
    send({ type: "store_upgrade_all" });
  };

  const handleToggleMod = (name: string, enabled: boolean) => {
    if (isNative) {
      send({ type: "mod_toggle", name, enabled });
    } else {
      setState((s) => ({
        ...s,
        installedMods: s.installedMods.map((m) => (m.name === name ? { ...m, enabled } : m)),
      }));
    }
  };

  const handleUninstallMod = (name: string) => {
    if (isNative) {
      send({ type: "mod_uninstall", name });
    } else {
      setState((s) => {
        const target = s.installedMods.find((m) => m.name === name);
        return {
          ...s,
          installedMods: s.installedMods.filter((m) => m.name !== name),
          storeMods: s.storeMods.map((sm) =>
            target && sm.file === target.file ? { ...sm, installed: null } : sm
          ),
          toast: `Uninstalled ${target?.displayName ?? name}`,
        };
      });
    }
  };

  const handleSubmitSuggestion = () => {
    if (!sugName.trim() || !sugDesc.trim() || !sugAuthor.trim() || !sugDll.trim()) return;
    if (isNative) {
      send({
        type: "submit_suggestion",
        name: sugName.trim(),
        version: sugVersion.trim() || "0.1.0",
        description: sugDesc.trim(),
        author_name: sugAuthor.trim(),
        author_github: sugGithub.trim(),
        author_discord: sugDiscord.trim(),
        author_x: sugX.trim(),
        author_website: sugWebsite.trim(),
        video_url: sugVideo.trim(),
        source: sugSource.trim(),
        dll_path: sugDll.trim(),
        ui_path: sugUi.trim(),
        thumbnail_path: sugThumb.trim(),
      });
    } else {
      setState((s) => ({
        ...s,
        suggestionResult: `Submitted "${sugName.trim()}" under Suggestion tag (hidden until approved by moderators).`,
        suggestionError: null,
        toast: `Submitted "${sugName.trim()}" as a Suggestion`,
      }));
    }
  };

  const handleSaveModConfig = (name: string, configText: string) => {
    if (isNative) {
      send({ type: "mod_save_config", name, config: configText });
    } else {
      setState((s) => ({
        ...s,
        installedMods: s.installedMods.map((m) => (m.name === name ? { ...m, configText } : m)),
      }));
    }
    setSavedNotice("Saved to mods/" + name + ".toml");
    setTimeout(() => setSavedNotice(null), 2500);
  };

  const filteredStore = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return state.storeMods;
    return state.storeMods.filter(
      (m) =>
        m.name.toLowerCase().includes(q) ||
        m.id.toLowerCase().includes(q) ||
        normalizeAuthor(m.author).name.toLowerCase().includes(q) ||
        m.description.toLowerCase().includes(q)
    );
  }, [state.storeMods, search]);

  const statusLines = state.status
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

  const hasUpgrades = state.storeMods.some((m) => m.installed && m.installed !== m.version && m.compatible);

  return (
    <div className="app">
      <div className="bg-glow bg-glow-1" />
      <div className="bg-glow bg-glow-2" />

      {/* Left Navigation Drawer */}
      <aside className={`drawer ${drawerOpen ? "open" : "collapsed"}`}>
        <div className="drawer-top">
          <div className="brand">
            <img className="logo-mark" src={viperLogo} alt="VIper" />
            {drawerOpen && (
              <div className="brand-text">
                <div className="title-row">
                  <h1>VIper</h1>
                  <span className="version-pill">v{state.version}</span>
                </div>
                <span className="subtitle">Mod Loader</span>
              </div>
            )}
          </div>
          <button
            type="button"
            className="drawer-toggle"
            title={drawerOpen ? "Collapse drawer" : "Expand drawer"}
            onClick={() => setDrawerOpen((o) => !o)}
          >
            <svg viewBox="0 0 16 16" width="15" height="15" fill="none">
              <path
                d={drawerOpen ? "M10 3.5L5.5 8L10 12.5" : "M6 3.5L10.5 8L6 12.5"}
                stroke="currentColor"
                strokeWidth="1.6"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
          </button>
        </div>

        {drawerOpen ? (
          <div className="mods-banner-link">
            <span className="mods-banner-eyebrow">JOIN COMMUNITY</span>
            <button
              type="button"
              className="mods-banner-row"
              onClick={() => send({ type: "open_url", url: SITE_URL })}
              title="Open https://gtaviper.net"
            >
              <span className="mods-banner-url">
                <span>gtaviper.net</span>
                <svg viewBox="0 0 16 16" width="14" height="14" fill="none" aria-hidden="true">
                  <path
                    d="M5.5 3.5H12.5V10.5M12.5 3.5L3.5 12.5"
                    stroke="currentColor"
                    strokeWidth="2"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                </svg>
              </span>
            </button>
            <button
              type="button"
              className="mods-banner-row"
              onClick={() => send({ type: "open_url", url: MODS_SITE_URL })}
              title="Open https://bit.ly/viper-mods"
            >
              <span className="mods-banner-url mods-banner-url-alt">
                <span>bit.ly/viper-mods</span>
                <svg viewBox="0 0 16 16" width="13" height="13" fill="none" aria-hidden="true">
                  <path
                    d="M5.5 3.5H12.5V10.5M12.5 3.5L3.5 12.5"
                    stroke="currentColor"
                    strokeWidth="2"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                </svg>
              </span>
            </button>
          </div>
        ) : (
          <button
            type="button"
            className="mods-banner-link compact"
            onClick={() => send({ type: "open_url", url: SITE_URL })}
            title="Open https://gtaviper.net"
          >
            <svg viewBox="0 0 16 16" width="18" height="18" fill="none" aria-hidden="true">
              <path
                d="M5.5 3.5H12.5V10.5M12.5 3.5L3.5 12.5"
                stroke="currentColor"
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
          </button>
        )}

        {((state.choosing && state.updateAvailable) || updating) && (
          <button
            type="button"
            className={`drawer-update-btn ${drawerOpen ? "" : "compact"} ${updating ? "updating" : ""}`}
            disabled={updating}
            onClick={handleUpdateOnly}
            title={
              updating
                ? "Updating VIper..."
                : `Update VIper to v${state.updateAvailable?.version ?? ""}`
            }
          >
            {updating ? (
              <span className="btn-spinner" aria-hidden="true" />
            ) : (
              <svg viewBox="0 0 16 16" width="14" height="14" fill="none" aria-hidden="true">
                <path
                  d="M8 2.5V10.5M8 10.5L4.8 7.3M8 10.5L11.2 7.3M3 13H13"
                  stroke="currentColor"
                  strokeWidth="1.8"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            )}
            {drawerOpen && (
              <span>
                {updating
                  ? "Updating..."
                  : `Update to v${state.updateAvailable?.version ?? ""}`}
              </span>
            )}
          </button>
        )}

        {!state.gameDir && (
          <button
            ref={gameDirBtnRef}
            type="button"
            className={`drawer-gamedir-note ${drawerOpen ? "" : "compact"} ${highlightGameDir ? "highlight" : ""}`}
            onClick={handlePickGameExe}
            title="Select your game .exe file"
          >
            <svg viewBox="0 0 16 16" width="15" height="15" fill="none" aria-hidden="true">
              <path
                d="M2.5 4.5C2.5 3.7 3.2 3 4 3H6.5L8 4.6H12C12.8 4.6 13.5 5.3 13.5 6.1V11.5C13.5 12.3 12.8 13 12 13H4C3.2 13 2.5 12.3 2.5 11.5V4.5Z"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinejoin="round"
              />
            </svg>
            {drawerOpen && (
              <span className="drawer-gamedir-text">
                <strong>Select game exe</strong>
                <span>Pick your game .exe file</span>
              </span>
            )}
          </button>
        )}

        <nav className="drawer-nav">
          <button
            type="button"
            className={`nav-item ${tab === "play" ? "active" : ""}`}
            onClick={() => handleOpenTab("play")}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" fill="currentColor">
              <path d="M4.2 2.8L13 8L4.2 13.2V2.8Z" />
            </svg>
            {drawerOpen && <span>Launcher</span>}
          </button>

          <button
            type="button"
            className={`nav-item ${tab === "marketplace" ? "active" : ""}`}
            onClick={() => handleOpenTab("marketplace")}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" fill="none">
              <path
                d="M2.5 5.5L3.8 2.5H12.2L13.5 5.5M2.5 5.5H13.5M2.5 5.5V12.5C2.5 13.1 2.9 13.5 3.5 13.5H12.5C13.1 13.5 13.5 13.1 13.5 12.5V5.5M6 8.5H10"
                stroke="currentColor"
                strokeWidth="1.4"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
            {drawerOpen && (
              <>
                <span className="nav-label">Mod Marketplace</span>
                {state.storeMods.length > 0 && (
                  <span className="nav-badge">{state.storeMods.length}</span>
                )}
              </>
            )}
          </button>

          <button
            type="button"
            className={`nav-item ${tab === "installed" ? "active" : ""}`}
            onClick={() => handleOpenTab("installed")}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" fill="none">
              <circle
                cx="8"
                cy="8"
                r="2.2"
                stroke="currentColor"
                strokeWidth="1.4"
              />
              <path
                d="M6.7 2.2L6.3 3.6C5.9 3.7 5.5 3.9 5.1 4.2L3.8 3.6L2.6 5.6L3.7 6.6C3.6 7.1 3.6 7.5 3.6 8C3.6 8.5 3.6 8.9 3.7 9.4L2.6 10.4L3.8 12.4L5.1 11.8C5.5 12.1 5.9 12.3 6.3 12.4L6.7 13.8H9.3L9.7 12.4C10.1 12.3 10.5 12.1 10.9 11.8L12.2 12.4L13.4 10.4L12.3 9.4C12.4 8.9 12.4 8.5 12.4 8C12.4 7.5 12.4 7.1 12.3 6.6L13.4 5.6L12.2 3.6L10.9 4.2C10.5 3.9 10.1 3.7 9.7 3.6L9.3 2.2H6.7Z"
                stroke="currentColor"
                strokeWidth="1.35"
                strokeLinejoin="round"
              />
            </svg>
            {drawerOpen && (
              <>
                <span className="nav-label">Mod Settings</span>
                <span className="nav-badge">{state.installedMods.length}</span>
              </>
            )}
          </button>

          {drawerOpen && <div className="nav-section-label">Creators</div>}

          <button
            type="button"
            className={`nav-item ${tab === "create" ? "active" : ""}`}
            onClick={() => handleOpenTab("create")}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" fill="none">
              <path
                d="M5.5 4.5L2 8L5.5 11.5M10.5 4.5L14 8L10.5 11.5M9 3L7 13"
                stroke="currentColor"
                strokeWidth="1.4"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
            {drawerOpen && <span className="nav-label">Create Mod</span>}
          </button>

          <button
            type="button"
            className={`nav-item ${tab === "upload" ? "active" : ""}`}
            onClick={() => handleOpenTab("upload")}
          >
            <svg viewBox="0 0 16 16" width="16" height="16" fill="none">
              <path
                d="M8 11V3M8 3L4.8 6.2M8 3L11.2 6.2M2.5 11.5V12.5C2.5 13.1 2.9 13.5 3.5 13.5H12.5C13.1 13.5 13.5 13.1 13.5 12.5V11.5"
                stroke="currentColor"
                strokeWidth="1.4"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
            {drawerOpen && <span className="nav-label">Upload Mod</span>}
          </button>
        </nav>

        {drawerOpen && (
          <div className="drawer-footer">
            <div className="victory-selector">
              <label className="victory-label" htmlFor="victory-select">
                VIctory Runtime
              </label>
              <select
                id="victory-select"
                className="victory-select"
                value={state.selectedRuntime ?? "__builtin__"}
                onChange={(e) => handleRuntimeChange(e.target.value)}
              >
                <option value="__builtin__">Default (trustno1-coder/VIctory-NVIDIA)</option>
                {state.runtimes.map((rt) => (
                  <option key={rt.id} value={rt.id} title={rt.value}>
                    {rt.name}
                  </option>
                ))}
                <option value="__add_victory__">+ Add new VIctory...</option>
                <option value="__add_custom__">+ Add new custom...</option>
              </select>
            </div>

            {state.betaVisible && (
              <label className="beta-toggle">
                <input
                  type="checkbox"
                  checked={state.betaEnabled}
                  onChange={handleToggleBeta}
                />
                <span className="toggle-track">
                  <span className="toggle-thumb" />
                </span>
                <span className="toggle-text">Become Beta Tester</span>
              </label>
            )}

            {state.switchOffer && (state.choosing || state.failed) && (
              <button
                type="button"
                className="switch-link"
                onClick={() => send({ type: "switch" })}
              >
                {state.switchOffer.prefix}{" "}
                <span className="switch-accent">{state.switchOffer.link}</span>
              </button>
            )}

            <div className="drawer-credits">
              Runtime:{" "}
              <button
                type="button"
                className="credit-link"
                onClick={() =>
                  send({ type: "open_url", url: "https://github.com/trustno1-coder/VIctory-NVIDIA" })
                }
              >
                VIctory-NVIDIA
              </button>{" "}
              /{" "}
              <button
                type="button"
                className="credit-link"
                onClick={() =>
                  send({ type: "open_url", url: "https://github.com/Marvisak/VIctory" })
                }
              >
                VIctory
              </button>
            </div>
          </div>
        )}
      </aside>

      {/* Main Content Area */}
      <main className="content">
        {addModal && (
          <div className="modal-backdrop" onClick={() => setAddModal(null)}>
            <div className="modal-card" onClick={(e) => e.stopPropagation()}>
              <h3>{addModal === "victory" ? "Add New VIctory" : "Add New Custom Command"}</h3>
              <div className="modal-field">
                <label htmlFor="rt-name">Name</label>
                <input
                  id="rt-name"
                  className="modal-input"
                  type="text"
                  placeholder={addModal === "victory" ? "e.g. VIctory Nightly" : "e.g. Custom Launcher"}
                  value={rtName}
                  onChange={(e) => setRtName(e.target.value)}
                  autoFocus
                />
              </div>
              <div className="modal-field">
                <label htmlFor="rt-val">
                  {addModal === "victory" ? "VIctory Executable Path" : "Command to Run"}
                </label>
                <div className="modal-input-row">
                  <input
                    id="rt-val"
                    className="modal-input mono"
                    type="text"
                    placeholder={
                      addModal === "victory"
                        ? "C:\\Path\\To\\victory.exe"
                        : 'my-runner.exe --run "{exe}"'
                    }
                    value={rtValue}
                    onChange={(e) => setRtValue(e.target.value)}
                  />
                  {addModal === "victory" && isNative && (
                    <button
                      type="button"
                      className="btn-ghost"
                      onClick={() => send({ type: "browse_victory" })}
                    >
                      Browse
                    </button>
                  )}
                </div>
                <span className="modal-hint">
                  {addModal === "victory"
                    ? "Invoked as: <path> run <patched.exe> --execute"
                    : "Use {exe} where the patched game executable path should go (or it will be appended)."}
                </span>
              </div>
              <div className="modal-actions">
                <button type="button" className="btn-ghost" onClick={() => setAddModal(null)}>
                  Cancel
                </button>
                <button
                  type="button"
                  className="btn-play btn-sm"
                  disabled={!rtName.trim() || !rtValue.trim()}
                  onClick={handleSubmitRuntime}
                >
                  Save &amp; Select
                </button>
              </div>
            </div>
          </div>
        )}
        {state.toast && <div className="toast">{state.toast}</div>}

        {/* PLAY / LAUNCHER TAB */}
        {tab === "play" && (
          <div className="view play-view">
            <section className="hero-banner">
              <div className="hero-left">
                <img className="hero-logo" src={viperLogo} alt="VIper logo" />
                <div className="hero-copy">
                  <div className="hero-eyebrow">
                    <span>GTA VI MOD LOADER</span>
                    {state.updateAvailable && (
                      <span className="update-pill">UPDATE v{state.updateAvailable.version}</span>
                    )}
                    {state.betaEnabled && <span className="beta-pill">BETA CHANNEL</span>}
                  </div>
                  <h2>
                    {state.updateAvailable
                      ? `VIper v${state.updateAvailable.version} is ready`
                      : "Ready to play with VIper"}
                  </h2>
                  <p>
                    {state.updateAvailable?.notes
                      ? state.updateAvailable.notes
                      : `${state.installedMods.filter((m) => m.enabled).length} active mod(s) linked cleanly into a separate copy — your original game files stay untouched. Press F4 in-game for the VIper Trainer.`}
                  </p>
                </div>
              </div>
              <div className="hero-cta">
                {state.failed ? (
                  <div className="cta-row">
                    <button
                      type="button"
                      className="btn-secondary"
                      onClick={() => send({ type: "open_log" })}
                    >
                      Open Log
                    </button>
                    <button
                      type="button"
                      className="btn-play"
                      onClick={() => send({ type: "close" })}
                    >
                      Close
                    </button>
                  </div>
                ) : updating ? (
                  <div className="cta-row">
                    <button
                      type="button"
                      className="btn-play btn-play-lg"
                      disabled
                    >
                      <span className="btn-spinner btn-spinner-light" aria-hidden="true" />
                      <span>Updating...</span>
                    </button>
                  </div>
                ) : state.waitingForGame ? (
                  <div className="cta-row">
                    <button
                      type="button"
                      className="btn-choose-exe"
                      onClick={handlePickGameExe}
                    >
                      <svg viewBox="0 0 16 16" width="16" height="16" fill="none" aria-hidden="true">
                        <path
                          d="M4 2.5H9.5L12.5 5.5V13.5H4V2.5ZM9.2 2.5V5.8H12.5"
                          stroke="currentColor"
                          strokeWidth="1.6"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                        />
                      </svg>
                      <span>Choose game exe file</span>
                    </button>
                  </div>
                ) : state.choosing && state.updateAvailable ? (
                  <div className="cta-stack">
                    <button
                      type="button"
                      className="btn-play btn-update-play"
                      onClick={handleUpdateAndPlay}
                    >
                      <svg viewBox="0 0 16 16" width="17" height="17" fill="none">
                        <path
                          d="M8 2.5V10.5M8 10.5L4.8 7.3M8 10.5L11.2 7.3M3 13H13"
                          stroke="currentColor"
                          strokeWidth="1.9"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                        />
                      </svg>
                      <span>Update &amp; Play</span>
                    </button>
                    <div className="cta-sub-row">
                      <button
                        type="button"
                        className="btn-secondary btn-play-sm"
                        onClick={handlePlay}
                      >
                        <svg viewBox="0 0 16 16" width="12" height="12" fill="currentColor">
                          <path d="M4 2.5L13.5 8L4 13.5V2.5Z" />
                        </svg>
                        <span>Play</span>
                      </button>
                      <button
                        type="button"
                        className="btn-ghost"
                        onClick={handleNoMods}
                      >
                        Without Mods
                      </button>
                    </div>
                  </div>
                ) : (
                  <div className="cta-row">
                    <button
                      type="button"
                      className="btn-play btn-play-lg"
                      disabled={!state.choosing}
                      onClick={handlePlay}
                    >
                      <svg viewBox="0 0 16 16" width="16" height="16" fill="currentColor">
                        <path d="M4 2.5L13.5 8L4 13.5V2.5Z" />
                      </svg>
                      <span>{state.choosing ? "Play" : "Launching..."}</span>
                    </button>
                    {state.choosing && (
                      <button
                        type="button"
                        className="btn-secondary"
                        onClick={handleNoMods}
                      >
                        Without Mods
                      </button>
                    )}
                  </div>
                )}
              </div>
            </section>

            <div className="play-grid">
              {state.steps.length > 0 && (
                <section className="card steps-card">
                  <div className="card-head">
                    <h3>Launch Pipeline</h3>
                    <span className="progress-pct">{state.progress}%</span>
                  </div>
                  <div className="steps-list">
                    {state.steps.map((step, idx) => (
                      <div key={idx} className={`step-row ${step.state}`}>
                        <StepIcon state={step.state} />
                        <span className="step-name">{step.name}</span>
                        {step.state === "now" && <span className="step-tag">Running</span>}
                        {step.state === "waiting" && (
                          <button
                            type="button"
                            className="btn-choose-exe btn-choose-exe-sm"
                            onClick={handlePickGameExe}
                          >
                            <svg viewBox="0 0 16 16" width="13" height="13" fill="none" aria-hidden="true">
                              <path
                                d="M4 2.5H9.5L12.5 5.5V13.5H4V2.5ZM9.2 2.5V5.8H12.5"
                                stroke="currentColor"
                                strokeWidth="1.6"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                              />
                            </svg>
                            <span>Choose game exe file</span>
                          </button>
                        )}
                        {step.state === "skipped" && <span className="step-tag muted">Skipped</span>}
                      </div>
                    ))}
                  </div>
                  <div className="progress-track">
                    <div
                      className={`progress-fill ${state.failed ? "failed" : ""}`}
                      style={{ width: `${Math.max(0, Math.min(100, state.progress))}%` }}
                    />
                  </div>
                </section>
              )}

              <section className={`card status-card ${state.failed ? "error" : ""}`}>
                <div className="card-head">
                  <h3>{state.failed ? "Launch Failed" : state.choosing ? "Ready" : "Status"}</h3>
                  <button
                    type="button"
                    className={`btn-ghost ${!state.gameDir ? "btn-needs-game" : ""}`}
                    aria-disabled={!state.gameDir}
                    title={!state.gameDir ? "You need to select game exe first" : undefined}
                    onClick={handleOpenModsFolder}
                  >
                    Mods Folder
                  </button>
                </div>
                <div className="status-body">
                  {statusLines.length > 0 ? (
                    statusLines.map((line, i) => (
                      <p key={i} className={i === 0 ? "status-primary" : "status-secondary"}>
                        {line}
                      </p>
                    ))
                  ) : (
                    <p className="status-secondary">Preparing VIper...</p>
                  )}
                </div>
                <div className="quick-links">
                  <button
                    type="button"
                    className="quick-card"
                    onClick={() => handleOpenTab("marketplace")}
                  >
                    <strong>Browse Mod Marketplace</strong>
                    <span>Install signed mods with one click</span>
                  </button>
                  <button
                    type="button"
                    className="quick-card"
                    onClick={() => handleOpenTab("installed")}
                  >
                    <strong>Mod Settings</strong>
                    <span>Toggle mods &amp; open per-mod settings UI</span>
                  </button>
                </div>
              </section>
            </div>
          </div>
        )}

        {/* MOD MARKETPLACE TAB */}
        {tab === "marketplace" && (
          <div className="view marketplace-view">
            <div className="view-header">
              <div>
                <h2>Mod Marketplace</h2>
                <p className="view-sub">Browse and install VIper mods directly into your mods folder.</p>
              </div>
              <div className="view-actions">
                {hasUpgrades && (
                  <button
                    type="button"
                    className={`btn-secondary ${!state.gameDir ? "btn-needs-game" : ""}`}
                    aria-disabled={!state.gameDir}
                    title={!state.gameDir ? "You need to select game exe first" : undefined}
                    onClick={handleUpgradeAll}
                  >
                    Update All
                  </button>
                )}
                <button
                  type="button"
                  className="btn-ghost"
                  onClick={() => send({ type: "store_refresh" })}
                >
                  {state.storeLoading ? "Refreshing..." : "Refresh"}
                </button>
              </div>
            </div>

            <div className="marketplace-search-bar">
              <svg className="search-icon" viewBox="0 0 16 16" width="16" height="16" fill="none">
                <circle cx="7.2" cy="7.2" r="4.8" stroke="currentColor" strokeWidth="1.6" />
                <path d="M10.9 10.9L14 14" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
              </svg>
              <input
                type="text"
                className="marketplace-search-input"
                placeholder="Search mods by name, author, or description..."
                value={search}
                onChange={(e) => setSearch(e.target.value)}
              />
              {search && (
                <button
                  type="button"
                  className="search-clear"
                  aria-label="Clear search"
                  onClick={() => setSearch("")}
                >
                  ×
                </button>
              )}
            </div>

            {state.storeError && (
              <div className="card status-card error">
                <p className="status-primary">Could not load Mod Marketplace</p>
                <p className="status-secondary">{state.storeError}</p>
              </div>
            )}

            {state.storeLoading && state.storeMods.length === 0 ? (
              <div className="empty-state">Loading Mod Marketplace...</div>
            ) : filteredStore.length === 0 ? (
              <div className="empty-state">
                {search ? "No mods match your search." : "No mods listed in the marketplace yet."}
              </div>
            ) : (
              <div className="mod-grid">
                {filteredStore.map((m) => {
                  const busy = state.storeBusyId === m.id;
                  const needsUpdate = Boolean(m.installed && m.installed !== m.version);
                  const author = normalizeAuthor(m.author);
                  return (
                    <article
                      key={m.id}
                      className="mod-poster-card"
                      onClick={() => setInspectStoreId(m.id)}
                    >
                      <div className="mod-poster-media">
                        {m.thumbnailUrl ? (
                          <img
                            src={m.thumbnailUrl}
                            alt={`${m.name} thumbnail`}
                            loading="lazy"
                            onError={(e) => {
                              e.currentTarget.style.display = "none";
                              const fallback = e.currentTarget.nextElementSibling as HTMLElement | null;
                              if (fallback) fallback.style.display = "flex";
                            }}
                          />
                        ) : null}
                        <div
                          className="mod-thumb-fallback"
                          style={m.thumbnailUrl ? { display: "none" } : undefined}
                        >
                          <span className="mod-thumb-monogram">{modMonogram(m.name)}</span>
                          <span className="mod-thumb-label">{m.id}</span>
                        </div>
                        <div className="mod-poster-top">
                          {m.installed && (
                            <span className="installed-pill">
                              {needsUpdate ? "Update" : "Installed"}
                            </span>
                          )}
                        </div>
                        <div className="mod-poster-scrim" />
                      </div>
                      <div className="mod-poster-footer">
                        <div className="mod-poster-title-wrap">
                          <h3>{m.name}</h3>
                          <span className="mod-poster-author">by {author.name}</span>
                        </div>
                      </div>
                    </article>
                  );
                })}
              </div>
            )}

            {inspectStoreId && (() => {
              const m = state.storeMods.find((x) => x.id === inspectStoreId);
              if (!m) return null;
              const busy = state.storeBusyId === m.id;
              const comingSoon = isComingSoon(m);
              const needsUpdate = Boolean(m.installed && m.installed !== m.version);
              const author = normalizeAuthor(m.author);
              return (
                <div className="modal-backdrop" onClick={() => setInspectStoreId(null)}>
                  <div className="modal-card mod-inspect-modal" onClick={(e) => e.stopPropagation()}>
                    <div className="mod-inspect-banner">
                      {m.thumbnailUrl ? (
                        <img src={m.thumbnailUrl} alt={m.name} />
                      ) : (
                        <div className="mod-thumb-fallback">
                          <span className="mod-thumb-monogram">{modMonogram(m.name)}</span>
                        </div>
                      )}
                    </div>
                    <div className="mod-inspect-head">
                      <div>
                        <h3>{m.name}</h3>
                        <div className="mod-meta">
                          <span>by {author.name}</span>
                          <span>·</span>
                          <span>v{m.version}</span>
                          <span>·</span>
                          <span>{formatSize(m.size)}</span>
                          {m.license && (
                            <>
                              <span>·</span>
                              <span>{m.license}</span>
                            </>
                          )}
                        </div>
                      </div>
                    </div>
                    <p className="guide-text">{m.description}</p>
                    {author.socials.length > 0 && (
                      <div className="author-socials">
                        {author.socials.map(([label, url]) => (
                          <button
                            key={label}
                            type="button"
                            className="social-chip"
                            title={url}
                            onClick={() => send({ type: "open_url", url })}
                          >
                            {formatSocialLabel(label)}
                          </button>
                        ))}
                      </div>
                    )}
                    {!comingSoon && !state.gameDir && (
                      <div className="needs-game-notice">
                        You need to select game exe first
                      </div>
                    )}
                    <div className="modal-actions">
                      <button
                        type="button"
                        className="btn-ghost"
                        onClick={() => setInspectStoreId(null)}
                      >
                        Close
                      </button>
                      {comingSoon ? (
                        <button
                          type="button"
                          className="btn-ghost"
                          disabled
                        >
                          Coming Soon
                        </button>
                      ) : !m.compatible ? (
                        <button
                          type="button"
                          className="btn-play btn-sm"
                          onClick={() => {
                            setInspectStoreId(null);
                            setTab("play");
                            setState((s) => ({
                              ...s,
                              toast: m.minViperVersion
                                ? `Please update VIper to v${m.minViperVersion}+ before installing ${m.name}.`
                                : `Please update VIper before installing ${m.name}.`,
                            }));
                          }}
                        >
                          {m.minViperVersion
                            ? `Update VIper to v${m.minViperVersion}+`
                            : "Update VIper First"}
                        </button>
                      ) : m.installed ? (
                        <>
                          {needsUpdate && (
                            <button
                              type="button"
                              className={`btn-play btn-sm ${!state.gameDir ? "btn-needs-game" : ""}`}
                              disabled={busy}
                              aria-disabled={!state.gameDir}
                              onClick={() => handleStoreInstall(m.id)}
                            >
                              {busy ? "Updating..." : `Update to v${m.version}`}
                            </button>
                          )}
                          <button
                            type="button"
                            className={`btn-ghost btn-danger ${!state.gameDir ? "btn-needs-game" : ""}`}
                            disabled={busy}
                            aria-disabled={!state.gameDir}
                            onClick={() => handleStoreRemove(m.id)}
                          >
                            {busy ? "..." : "Remove"}
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          className={`btn-play btn-sm ${!state.gameDir ? "btn-needs-game" : ""}`}
                          disabled={busy}
                          aria-disabled={!state.gameDir}
                          onClick={() => handleStoreInstall(m.id)}
                        >
                          {busy ? "Installing..." : "Install Mod"}
                        </button>
                      )}
                    </div>
                  </div>
                </div>
              );
            })()}
          </div>
        )}

        {/* MOD SETTINGS TAB */}
        {tab === "installed" && (
          <div className="view installed-view">
            {activeMod ? (
              <>
                <div className="view-header">
                  <div style={{ display: "flex", alignItems: "center", gap: "12px" }}>
                    <button
                      type="button"
                      className="btn-ghost"
                      onClick={() => setSelectedMod(null)}
                    >
                      ← Back
                    </button>
                    <div>
                      <h2>{activeMod.displayName || activeMod.name}</h2>
                      <p className="view-sub">
                        {activeMod.file} · {activeMod.enabled ? "Enabled" : "Disabled"}
                        {activeMod.storeVersion ? ` · v${activeMod.storeVersion}` : ""}
                        {activeMod.hasUpdate && activeMod.latestVersion
                          ? ` (v${activeMod.latestVersion} available)`
                          : ""}
                      </p>
                    </div>
                  </div>
                  <div className="view-actions">
                    <label
                      className="mini-toggle"
                      title={activeMod.enabled ? "Disable mod" : "Enable mod"}
                    >
                      <input
                        type="checkbox"
                        checked={activeMod.enabled}
                        onChange={(e) => handleToggleMod(activeMod.name, e.target.checked)}
                      />
                      <span className="toggle-track">
                        <span className="toggle-thumb" />
                      </span>
                    </label>
                    {activeMod.hasUpdate && activeMod.storeId && (
                      <button
                        type="button"
                        className="btn-play btn-sm"
                        disabled={state.storeBusyId === activeMod.storeId}
                        onClick={() => handleStoreInstall(activeMod.storeId!)}
                      >
                        {state.storeBusyId === activeMod.storeId
                          ? "Updating..."
                          : `Update to v${activeMod.latestVersion}`}
                      </button>
                    )}
                    {!activeMod.customUiHtml && (
                      <button
                        type="button"
                        className="btn-ghost"
                        onClick={() => setRawMode((r) => !r)}
                      >
                        {rawMode ? "Form View" : "Raw TOML"}
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn-ghost btn-danger"
                      onClick={() => {
                        handleUninstallMod(activeMod.name);
                        setSelectedMod(null);
                      }}
                    >
                      Uninstall
                    </button>
                  </div>
                </div>

                {savedNotice && <div className="saved-banner">{savedNotice}</div>}

                <section className="card mod-detail" style={{ flex: 1 }}>
                  <div className="mod-interface-host">
                    {activeMod.customUiHtml ? (
                      <iframe
                        key={activeMod.name}
                        ref={iframeRef}
                        className="mod-iframe"
                        title={`${activeMod.name} interface`}
                        sandbox="allow-scripts"
                        srcDoc={injectViperModApi(activeMod.customUiHtml, activeMod.name)}
                        onLoad={() => {
                          iframeRef.current?.contentWindow?.postMessage(
                            { type: "viper_mod_config", name: activeMod.name, config: activeMod.configText },
                            "*"
                          );
                        }}
                      />
                    ) : rawMode || draftEntries.length === 0 ? (
                      <div className="raw-editor">
                        <textarea
                          value={draftConfig}
                          placeholder="# Mod settings (mods/<name>.toml)"
                          onChange={(e) => setDraftConfig(e.target.value)}
                        />
                        <div className="editor-foot">
                          <span className="hint-text">
                            Tip: a mod can also drop <code>mods/{activeMod.name}.ui.html</code> to provide its own custom interface here.
                          </span>
                          <button
                            type="button"
                            className="btn-play btn-sm"
                            onClick={() => handleSaveModConfig(activeMod.name, draftConfig)}
                          >
                            Save Settings
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div className="form-editor">
                        <div className="form-rows">
                          {draftEntries.map((entry, idx) => (
                            <div key={`${entry.section}.${entry.key}`} className="form-row">
                              <div className="form-label">
                                <span className="form-section">[{entry.section}]</span>
                                <strong>{entry.key}</strong>
                              </div>
                              {entry.kind === "bool" ? (
                                <label className="mini-toggle">
                                  <input
                                    type="checkbox"
                                    checked={entry.value === "true"}
                                    onChange={(e) => {
                                      const next = draftEntries.map((it, i) =>
                                        i === idx ? { ...it, value: e.target.checked ? "true" : "false" } : it
                                      );
                                      setDraftEntries(next);
                                      setDraftConfig(serializeSimpleToml(next));
                                    }}
                                  />
                                  <span className="toggle-track">
                                    <span className="toggle-thumb" />
                                  </span>
                                </label>
                              ) : (
                                <input
                                  type="text"
                                  className="form-input"
                                  value={entry.value}
                                  onChange={(e) => {
                                    const next = draftEntries.map((it, i) =>
                                      i === idx ? { ...it, value: e.target.value } : it
                                    );
                                    setDraftEntries(next);
                                    setDraftConfig(serializeSimpleToml(next));
                                  }}
                                />
                              )}
                            </div>
                          ))}
                        </div>
                        <div className="editor-foot">
                          <span className="hint-text">
                            Saved to <code>mods/{activeMod.name}.toml</code> (applied next launch).
                          </span>
                          <button
                            type="button"
                            className="btn-play btn-sm"
                            onClick={() => handleSaveModConfig(activeMod.name, serializeSimpleToml(draftEntries))}
                          >
                            Save Settings
                          </button>
                        </div>
                      </div>
                    )}
                  </div>
                </section>
              </>
            ) : (
              <>
                <div className="view-header">
                  <div>
                    <h2>Mod Settings</h2>
                    <p className="view-sub">
                      Click any installed mod to configure its settings, or toggle mods on and off.
                    </p>
                  </div>
                  <div className="view-actions">
                    {state.installedMods.some((m) => m.hasUpdate) && (
                      <button
                        type="button"
                        className={`btn-play btn-sm ${!state.gameDir ? "btn-needs-game" : ""}`}
                        aria-disabled={!state.gameDir}
                        onClick={handleUpgradeAll}
                      >
                        Update All
                      </button>
                    )}
                    <button
                      type="button"
                      className={`btn-ghost ${!state.gameDir ? "btn-needs-game" : ""}`}
                      aria-disabled={!state.gameDir}
                      title={!state.gameDir ? "You need to select game exe first" : undefined}
                      onClick={handleOpenModsFolder}
                    >
                      Open Mods Folder
                    </button>
                    <button
                      type="button"
                      className="btn-ghost"
                      onClick={() => send({ type: "mods_refresh" })}
                    >
                      Refresh
                    </button>
                  </div>
                </div>

                {state.installedMods.length === 0 ? (
                  <div className="empty-state">
                    No mods found in your mods folder yet. Visit the Mod Marketplace or drop a <code>.dll</code> into <code>mods/</code>.
                  </div>
                ) : (
                  <div className="mod-grid">
                    {state.installedMods.map((m) => {
                      const storeMatch = state.storeMods.find(
                        (s) => (m.storeId && s.id === m.storeId) || s.file === m.file
                      );
                      const title = m.displayName || storeMatch?.name || m.name;
                      const thumbUrl = storeMatch?.thumbnailUrl;
                      return (
                        <article
                          key={m.name}
                          className={`mod-poster-card ${!m.enabled ? "disabled" : ""}`}
                          onClick={() => setSelectedMod(m.name)}
                        >
                          <div className="mod-poster-media">
                            {thumbUrl ? (
                              <img
                                src={thumbUrl}
                                alt={`${title} thumbnail`}
                                loading="lazy"
                                onError={(e) => {
                                  e.currentTarget.style.display = "none";
                                  const fallback = e.currentTarget.nextElementSibling as HTMLElement | null;
                                  if (fallback) fallback.style.display = "flex";
                                }}
                              />
                            ) : null}
                            <div
                              className="mod-thumb-fallback"
                              style={thumbUrl ? { display: "none" } : undefined}
                            >
                              <span className="mod-thumb-monogram">{modMonogram(title)}</span>
                              <span className="mod-thumb-label">{m.name}</span>
                            </div>
                            <div className="mod-poster-top">
                              <span className="installed-pill">
                                {m.hasUpdate
                                  ? "Update"
                                  : m.enabled
                                    ? "Enabled"
                                    : "Disabled"}
                              </span>
                            </div>
                            <div className="mod-poster-scrim" />
                          </div>
                          <div className="mod-poster-footer">
                            <div className="mod-poster-title-wrap">
                              <h3>{title}</h3>
                              <span className="mod-poster-author">
                                {m.file} · {formatSize(m.size)}
                              </span>
                            </div>
                            <label
                              className="mini-toggle"
                              onClick={(e) => e.stopPropagation()}
                            >
                              <input
                                type="checkbox"
                                checked={m.enabled}
                                onChange={(e) => handleToggleMod(m.name, e.target.checked)}
                              />
                              <span className="toggle-track">
                                <span className="toggle-thumb" />
                              </span>
                            </label>
                          </div>
                        </article>
                      );
                    })}
                  </div>
                )}
              </>
            )}
          </div>
        )}

        {/* CREATE MOD TAB */}
        {tab === "create" && (
          <div className="view guide-view">
            <div className="view-header">
              <div>
                <h2>Create a Mod</h2>
                <p className="view-sub">
                  Copy this prompt into Claude Code, Cursor, Codex, or any coding agent and finish it with your idea.
                </p>
              </div>
            </div>

            <section className="card guide-card">
              <div className="prompt-box">
                <p className="prompt-text">{CREATE_MOD_PROMPT}</p>
                <div className="prompt-actions">
                  <button
                    type="button"
                    className="btn-play btn-sm"
                    onClick={() => copyText("prompt", CREATE_MOD_PROMPT)}
                  >
                    {copiedKey === "prompt" ? "Copied!" : "Copy Prompt"}
                  </button>
                  <button
                    type="button"
                    className="btn-ghost"
                    onClick={() => send({ type: "open_url", url: REPO_URL })}
                  >
                    Open Repo
                  </button>
                </div>
              </div>
            </section>
          </div>
        )}

        {/* UPLOAD MOD (SUGGESTION) TAB */}
        {tab === "upload" && (
          <div className="view guide-view">
            <div className="view-header">
              <div>
                <h2>Upload a Mod</h2>
                <p className="view-sub">
                  Submit your mod directly from the launcher. Uploads are tagged <strong>Suggestion</strong> (hidden from players until moderators review and approve them).
                </p>
              </div>
            </div>

            <section className="card upload-form-card">
              {state.suggestionResult && (
                <div className="saved-banner">{state.suggestionResult}</div>
              )}
              {state.suggestionError && (
                <div className="card status-card error">
                  <p className="status-primary">{state.suggestionError}</p>
                </div>
              )}

              <div className="upload-grid">
                <div className="modal-field">
                  <label htmlFor="sug-name">Mod Name *</label>
                  <input
                    id="sug-name"
                    className="modal-input"
                    type="text"
                    placeholder="e.g. Spotify FM"
                    value={sugName}
                    onChange={(e) => setSugName(e.target.value)}
                  />
                </div>
                <div className="modal-field">
                  <label htmlFor="sug-ver">Version *</label>
                  <input
                    id="sug-ver"
                    className="modal-input mono"
                    type="text"
                    placeholder="0.1.0"
                    value={sugVersion}
                    onChange={(e) => setSugVersion(e.target.value)}
                  />
                </div>
                <div className="modal-field full">
                  <label htmlFor="sug-desc">Description *</label>
                  <input
                    id="sug-desc"
                    className="modal-input"
                    type="text"
                    placeholder="What does your mod do?"
                    value={sugDesc}
                    onChange={(e) => setSugDesc(e.target.value)}
                  />
                </div>
                <div className="modal-field">
                  <label htmlFor="sug-author">Author Name *</label>
                  <input
                    id="sug-author"
                    className="modal-input"
                    type="text"
                    placeholder="Your handle or name"
                    value={sugAuthor}
                    onChange={(e) => setSugAuthor(e.target.value)}
                  />
                </div>
                <div className="modal-field">
                  <label htmlFor="sug-video">Demo Video URL (optional)</label>
                  <input
                    id="sug-video"
                    className="modal-input"
                    type="text"
                    placeholder="https://youtube.com/... or streamable link"
                    value={sugVideo}
                    onChange={(e) => setSugVideo(e.target.value)}
                  />
                </div>
                <FilePickerField
                  label="Release DLL *"
                  target="suggestion_dll"
                  accept=".dll"
                  emptyLabel="Choose mod .dll file"
                  hint="Compiled Windows DLL"
                  value={sugDll}
                  isNative={isNative}
                  onChange={setSugDll}
                />
                <FilePickerField
                  label="Config UI HTML (optional)"
                  target="suggestion_ui"
                  accept=".html,.htm"
                  emptyLabel="Choose .ui.html file"
                  hint="Optional custom settings UI"
                  value={sugUi}
                  isNative={isNative}
                  onChange={setSugUi}
                />
                <FilePickerField
                  label="Thumbnail Image (optional)"
                  target="suggestion_thumb"
                  accept="image/png,image/jpeg,image/webp,.png,.jpg,.jpeg,.webp"
                  emptyLabel="Choose thumbnail image"
                  hint="PNG, JPG, or WebP"
                  value={sugThumb}
                  isNative={isNative}
                  onChange={setSugThumb}
                />
                <div className="modal-field">
                  <label htmlFor="sug-source">Source Repo URL (optional)</label>
                  <input
                    id="sug-source"
                    className="modal-input"
                    type="text"
                    placeholder="https://github.com/..."
                    value={sugSource}
                    onChange={(e) => setSugSource(e.target.value)}
                  />
                </div>
                <div className="modal-field">
                  <label htmlFor="sug-gh">Author GitHub (optional)</label>
                  <input
                    id="sug-gh"
                    className="modal-input"
                    type="text"
                    placeholder="https://github.com/..."
                    value={sugGithub}
                    onChange={(e) => setSugGithub(e.target.value)}
                  />
                </div>
                <div className="modal-field">
                  <label htmlFor="sug-dc">Author Discord / X / Website (optional)</label>
                  <div className="socials-inline">
                    <input
                      id="sug-dc"
                      className="modal-input"
                      type="text"
                      placeholder="Discord URL"
                      value={sugDiscord}
                      onChange={(e) => setSugDiscord(e.target.value)}
                    />
                    <input
                      className="modal-input"
                      type="text"
                      placeholder="X URL"
                      value={sugX}
                      onChange={(e) => setSugX(e.target.value)}
                    />
                    <input
                      className="modal-input"
                      type="text"
                      placeholder="Website"
                      value={sugWebsite}
                      onChange={(e) => setSugWebsite(e.target.value)}
                    />
                  </div>
                </div>
              </div>

              <div className="editor-foot">
                <span className="hint-text">
                  Uploaded directly to the VIper Mod Library under the <code>Suggestion</code> tag for moderator review.
                </span>
                <button
                  type="button"
                  className="btn-play btn-sm"
                  disabled={
                    Boolean(state.suggestionSubmitting) ||
                    !sugName.trim() ||
                    !sugDesc.trim() ||
                    !sugAuthor.trim() ||
                    !sugDll.trim()
                  }
                  onClick={handleSubmitSuggestion}
                >
                  {state.suggestionSubmitting ? "Uploading..." : "Submit Mod Suggestion"}
                </button>
              </div>
            </section>
          </div>
        )}
      </main>
    </div>
  );
}
