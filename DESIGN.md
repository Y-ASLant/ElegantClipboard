---
name: ElegantClipboard
description: Native desktop clipboard manager built with GPUI Kit
colors:
  primary: "#1a7770"
  primary-hover: "#17625c"
  primary-active: "#18524e"
  primary-text-dark: "#9bc8c3"
  primary-subtle-light: "#e3f0ee"
  primary-subtle-dark: "#1c3330"
  ring: "#698986"
  accent-blue: "#185abc"
  accent-orange: "#c2410c"
  accent-rouge: "#9d2933"
  surface-light: "#ffffff"
  surface-dark: "#22252b"
  canvas-light: "#ffffff"
  canvas-dark: "#15171b"
  foreground-light: "#18181b"
  foreground-dark: "#f1f3f5"
  subtle-light: "#fafafa"
  subtle-dark: "#1b1e23"
  muted-light: "#f4f4f5"
  muted-dark: "#2d3138"
  border-light: "#e4e4e7"
  border-dark: "#3a4049"
  emphasized-light: "#d4d4d8"
  emphasized-dark: "#515b69"
  secondary-text-light: "#52525b"
  secondary-text-dark: "#b5becb"
  material-fill-light: "#f2f3f5"
  material-fill-dark: "#414752"
  danger: "#dc2626"
  danger-dark: "#f87171"
  success: "#15803d"
  success-dark: "#4ade80"
  warning: "#b45309"
  warning-dark: "#fbbf24"
  overlay-ink: "#09090b"
typography:
  title:
    fontFamily: "Microsoft YaHei UI, .SystemUIFont, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 600
    lineHeight: 1.3
  dialog:
    fontFamily: "Microsoft YaHei UI, .SystemUIFont, system-ui, sans-serif"
    fontSize: "16px"
    fontWeight: 400
    lineHeight: 1.5
  body:
    fontFamily: "Microsoft YaHei UI, .SystemUIFont, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.6
  label:
    fontFamily: "Microsoft YaHei UI, .SystemUIFont, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
rounded:
  none: "0px"
  sm: "4px"
  md: "8px"
  lg: "16px"
  system: "theme-default"
spacing:
  1: "4px"
  2: "8px"
  3: "12px"
  4: "16px"
  6: "24px"
  page: "12px"
  control: "32px"
  control-large: "36px"
  control-compact: "28px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "#ffffff"
    rounded: "{rounded.system}"
    height: "{spacing.control-large}"
    padding: "0 16px"
  button-primary-hover:
    backgroundColor: "{colors.primary-hover}"
    textColor: "#ffffff"
  button-secondary:
    backgroundColor: "{colors.muted-light}"
    textColor: "{colors.foreground-light}"
    rounded: "{rounded.system}"
    height: "{spacing.control}"
  button-danger:
    backgroundColor: "#b91c1c"
    textColor: "#ffffff"
    rounded: "{rounded.system}"
    height: "{spacing.control-large}"
  input-field:
    backgroundColor: "{colors.emphasized-light}"
    textColor: "{colors.foreground-light}"
    rounded: "{rounded.system}"
    height: "{spacing.control}"
    padding: "0 12px"
  history-card:
    backgroundColor: "{colors.surface-light}"
    textColor: "{colors.foreground-light}"
    rounded: "{rounded.system}"
    padding: "10px"
  search-input:
    backgroundColor: "{colors.emphasized-light}"
    textColor: "{colors.foreground-light}"
    rounded: "{rounded.system}"
    height: "{spacing.control}"
    typography: "{typography.body}"
  tab-segment:
    backgroundColor: "{colors.muted-light}"
    textColor: "{colors.secondary-text-light}"
    rounded: "{rounded.system}"
    height: "{spacing.control}"
  tab-segment-active:
    backgroundColor: "{colors.surface-light}"
    textColor: "{colors.primary}"
  dialog-shell:
    backgroundColor: "{colors.surface-light}"
    textColor: "{colors.foreground-light}"
    rounded: "{rounded.system}"
    width: "448px"
    padding: "16px"
---

# ElegantClipboard design system

The tokens above describe the baseline palette and measurements. Runtime colors, fonts, corners, and motion come from [the shared theme](crates/clipboard-gpui/src/design_system.rs) and [layout constants](crates/clipboard-gpui/src/visual.rs).

## Hierarchy

- Keep the search field, toolbar, and visible rows aligned. Show the target and count inside search, not in a second status area.
- Give clipboard content more space than actions or metadata. Distinguish keyboard focus, selection, and hover even with motion disabled.
- Use one accent family at a time. Reserve warning and danger colors for conditions that require attention.
- Apply native window material once at the shell. Keep menus and dialogs legible over any desktop background. In Frosted/Mica mode the shell veil is low-alpha and content, hover, and selection layers stay translucent over the theme-matched Mica/Acrylic backdrop; verify text contrast against that layered surface. Background density scales the shell and content veils: 0 shows the pure backdrop with outline-only cards, the saved default 72 keeps the low-alpha layers, and 100 densifies them; control faces stay at a readable opacity across the range.

## Interaction

Use [GPUI Kit](https://gpui-kit.com/zh-CN/component) for catalog interactions. Use GPUI primitives for application-specific content such as history cards, drag previews, and the window grip.

Keep feedback next to the changing value when the result is visible. Use desktop notifications for transient messages and inline alerts for actionable conditions.

[Product principles](PRODUCT.md) · [Control, layout, and interaction rules](docs/UI_GUIDELINES.md)
