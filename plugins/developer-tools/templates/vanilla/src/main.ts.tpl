import { sol } from "@sol/sdk";
import "./style.css";

const app = document.querySelector("#app");

if (app instanceof HTMLDivElement) {
  app.innerHTML = `
    <div class="app">
      <header class="brand">
        <span class="logo">{ }</span>
        <div>
          <h1 class="title" data-title></h1>
          <p class="subtitle">Vanilla + Sol SDK</p>
        </div>
      </header>
      <section class="card">
        <p class="label">进入时的关键词</p>
        <p class="query" data-query>在启动器中输入内容后回车</p>
      </section>
      <div class="actions">
        <button class="button" data-count>点击 0</button>
        <button class="button secondary" data-reset>重置</button>
      </div>
      <p class="hint">修改 __MAIN_FILE__，开发服务器会热更新此页面。</p>
    </div>
  `;

  const title = app.querySelector("[data-title]");
  if (title instanceof HTMLElement) title.textContent = document.title;

  const query = app.querySelector("[data-query]");
  const counter = app.querySelector("[data-count]");
  const reset = app.querySelector("[data-reset]");
  let count = 0;
  const renderCount = () => {
    if (counter instanceof HTMLButtonElement) counter.textContent = `点击 ${count}`;
  };
  if (counter instanceof HTMLButtonElement) {
    counter.addEventListener("click", () => {
      count += 1;
      renderCount();
    });
  }
  if (reset instanceof HTMLButtonElement) {
    reset.addEventListener("click", () => {
      count = 0;
      renderCount();
    });
  }

  sol.lifecycle.onEnter((ctx) => {
    if (query instanceof HTMLElement) query.textContent = ctx.query || "在启动器中输入内容后回车";
  });
  void sol.commands.ready();
}
