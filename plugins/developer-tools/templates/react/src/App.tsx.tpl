import { useEffect, useState } from "react";
import { sol } from "@sol/sdk";

export default function App() {
  const [query, setQuery] = useState("");
  const [count, setCount] = useState(0);

  useEffect(() => {
    const unsubscribe = sol.lifecycle.onEnter((ctx) => setQuery(ctx.query));
    void sol.commands.ready();
    return unsubscribe;
  }, []);

  return (
    <div className="app">
      <header className="brand">
        <span className="logo">R</span>
        <div>
          <h1 className="title">__PLUGIN_NAME__</h1>
          <p className="subtitle">React + Sol SDK</p>
        </div>
      </header>
      <section className="card">
        <p className="label">进入时的关键词</p>
        <p className="query">{query || "在启动器中输入内容后回车"}</p>
      </section>
      <div className="actions">
        <button className="button" onClick={() => setCount(count + 1)}>
          点击 {count}
        </button>
        <button className="button secondary" onClick={() => setCount(0)}>
          重置
        </button>
      </div>
      <p className="hint">修改 __APP_FILE__，开发服务器会热更新此页面。</p>
    </div>
  );
}
