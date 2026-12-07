import type { PluginProjectFramework, PluginProjectKind, PluginProjectLanguage } from "@sol/sdk";
import defaultIcon from "../../templates/icons/default.svg.tpl?raw";

/** 新建工程未上传图片时使用内置默认图标。 */
export const DEFAULT_ICON_SVG = defaultIcon;

/** 品牌图标使用内联 SVG，避免额外资源请求与色块占位。 */
const VUE_LOGO = `<svg viewBox="0 0 261.76 226.69" xmlns="http://www.w3.org/2000/svg"><path d="M161.1 0l-30.2 52.35L100.65 0H0l130.88 226.69L261.76 0z" fill="#41b883"/><path d="M161.1 0l-30.2 52.35L100.65 0H52.35l78.53 136.01L209.42 0z" fill="#34495e"/></svg>`;
const REACT_LOGO = `<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg" fill="none" stroke="#149eca" stroke-width="1.3"><circle cx="12" cy="12" r="1.9" fill="#149eca" stroke="none"/><ellipse cx="12" cy="12" rx="10.2" ry="4.2"/><ellipse cx="12" cy="12" rx="10.2" ry="4.2" transform="rotate(60 12 12)"/><ellipse cx="12" cy="12" rx="10.2" ry="4.2" transform="rotate(120 12 12)"/></svg>`;
const VANILLA_LOGO = `<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg" fill="none" stroke="#64748b" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M9.2 3.5c-2 0-2.4.9-2.4 2.9v2.3c0 1.7-.8 2.4-2.3 3.3 1.5.9 2.3 1.6 2.3 3.3v2.3c0 2 .4 2.9 2.4 2.9"/><path d="M14.8 3.5c2 0 2.4.9 2.4 2.9v2.3c0 1.7.8 2.4 2.3 3.3-1.5.9-2.3 1.6-2.3 3.3v2.3c0 2-.4 2.9-2.4 2.9"/></svg>`;
const TS_LOGO = `<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><rect width="24" height="24" rx="4" fill="#3178c6"/><text x="12" y="16.6" text-anchor="middle" font-family="Segoe UI, system-ui, sans-serif" font-size="10.5" font-weight="700" fill="#ffffff">TS</text></svg>`;
const JS_LOGO = `<svg viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg"><rect width="24" height="24" rx="4" fill="#f7df1e"/><text x="12" y="16.6" text-anchor="middle" font-family="Segoe UI, system-ui, sans-serif" font-size="10.5" font-weight="700" fill="#1f1f1f">JS</text></svg>`;

export interface FrameworkOption {
  id: PluginProjectFramework;
  label: string;
  hint: string;
  logo: string;
}

/** 只保留最常用的模板，其余框架仍可按需手动接入。 */
export const FRAMEWORKS: FrameworkOption[] = [
  { id: "vue", label: "Vue 3", hint: "Vue 3 + @sol/ui", logo: VUE_LOGO },
  { id: "react", label: "React", hint: "React 19", logo: REACT_LOGO },
  { id: "vanilla", label: "Vanilla", hint: "原生 DOM", logo: VANILLA_LOGO },
];

export interface KindOption {
  id: PluginProjectKind;
  labelKey: string;
  hintKey: string;
}

export const KINDS: KindOption[] = [
  { id: "ui", labelKey: "form.kind.ui", hintKey: "form.kind.uiHint" },
  { id: "script", labelKey: "form.kind.script", hintKey: "form.kind.scriptHint" },
  { id: "mixed", labelKey: "form.kind.mixed", hintKey: "form.kind.mixedHint" },
];

export interface LanguageOption {
  id: PluginProjectLanguage;
  label: string;
  logo: string;
}

export const LANGUAGES: LanguageOption[] = [
  { id: "ts", label: "TypeScript", logo: TS_LOGO },
  { id: "js", label: "JavaScript", logo: JS_LOGO },
];
