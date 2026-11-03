import { sol } from "@sol/sdk";

const selection = document.getElementById("selection") as HTMLDivElement;
const hint = document.getElementById("hint") as HTMLDivElement;
const closeButton = document.getElementById("close") as HTMLButtonElement;

let start: { x: number; y: number } | null = null;

function close(): void {
  void sol.window.close().catch(() => undefined);
}

function draw(clientX: number, clientY: number): void {
  if (!start) {
    return;
  }
  const left = Math.min(start.x, clientX);
  const top = Math.min(start.y, clientY);
  const width = Math.abs(clientX - start.x);
  const height = Math.abs(clientY - start.y);
  selection.style.left = `${left}px`;
  selection.style.top = `${top}px`;
  selection.style.width = `${width}px`;
  selection.style.height = `${height}px`;
  hint.textContent = `自定义选区 ${width} × ${height}；Esc 或按钮关闭`;
}

closeButton.addEventListener("click", close);
closeButton.addEventListener("pointerdown", (event) => event.stopPropagation());
window.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && !event.isComposing) {
    event.preventDefault();
    close();
  }
});
window.addEventListener("pointerdown", (event) => {
  start = { x: event.clientX, y: event.clientY };
  selection.hidden = false;
  draw(event.clientX, event.clientY);
});
window.addEventListener("pointermove", (event) => {
  if (start) {
    draw(event.clientX, event.clientY);
  }
});
window.addEventListener("pointerup", (event) => {
  draw(event.clientX, event.clientY);
  start = null;
});

void sol.commands.ready();
