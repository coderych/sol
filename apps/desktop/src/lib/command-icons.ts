const icons = import.meta.glob<string>("../assets/commands/*.png", {
  eager: true,
  query: "?url",
  import: "default",
});

export function commandIcon(commandId?: string): string | null {
  if (!commandId?.startsWith("sol:")) return null;
  if (commandId === "sol:about") return "/app-icon.png";
  return icons[`../assets/commands/${commandId.slice(4)}.png`] ?? null;
}
