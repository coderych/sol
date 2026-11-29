# Sol 账号同步服务

[服务端 SQL](supabase/migrations) 按顺序创建 10 张表、同步接口、访问策略和 3 个私有存储桶。账号登录由 Supabase Auth 负责；ZIP 的字节校验由 [publish-package](supabase/functions/publish-package/index.ts) 负责，仅运行 SQL 不会发布这个函数。

## 部署到 Supabase

在本机安装 Supabase CLI 3.4+ 并执行 `supabase login`。从项目设置复制 **Project ID**（20 位 project ref），在仓库根目录运行：

```sh
node server/deploy.mjs <project-ref>
```

首次安装不需要删除或重建数据库。脚本在指定项目中创建同步对象，不覆盖同名对象；成功后才发布函数，函数发布失败可以原样重跑。使用开启 Auth、Data API（暴露 `public`）和 Storage 的项目；不要把 `sync` 加入暴露列表。线上开启邮箱确认、关闭匿名登录。

桌面端默认使用已部署的 Sol 项目，不需要 `.env` 文件。点击设置左下角「登录」，在弹窗中用邮箱登录或注册，也可在系统浏览器完成 GitHub 授权后回到 Sol。关闭弹窗会留在原栏目，并取消正在等待的 GitHub 授权。登录成功后进入「账号与同步」，之后可从左下角账号再次打开。界面用登录邮箱标识账号（无邮箱时显示账号 ID），桌面端不读写 `sync.users.display_name`。

同一设备可切换账号，每个账号分别记住本机的自动同步开关和范围。首次登录默认手动，不会上传内容；点「立即同步」即可同步所选范围，无须开启自动同步。应用设置、插件安装包、插件设置和插件数据默认选中，剪贴板历史默认关闭。剪贴板文件需要在历史同步之外单独开启。关闭范围不删除已有数据。

仅在连接自建项目或本地测试时，才需同时覆盖 `SOL_WORKSPACE_URL` 和 `SOL_WORKSPACE_PUBLIC_KEY`（publishable key）。启动时的配置优先于打包时的配置；覆盖不完整或格式无效时不会回退到官方项目。不要将管理 token、数据库密码或服务端密钥用于桌面端。

自建项目要支持 GitHub，需在 Supabase Auth 启用 GitHub Provider，把该项目的 `/auth/v1/callback` 地址填入 GitHub OAuth App；在 Supabase 的 Redirect URLs 中加入 `http://127.0.0.1:53682/callback`。前者让 GitHub 返回 Supabase，后者让 Supabase 返回桌面端。GitHub Client Secret 只放服务端。

## 表与字段

以下表都在 `sync` 中。前六张表还有 `revision bigint`、`deleted_at timestamptz`：客户端按版本拉取，离线设备也能知道哪些记录已删除。用户外键指向 `auth.users.id`；邮箱、密码与会话不在业务表中。

| 表                     | 主键                                     | 其余业务字段                                                                                                                                                                                               |
| ---------------------- | ---------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `users`                | `id uuid`                                | `display_name text`                                                                                                                                                                                        |
| `user_settings`        | `user_id uuid, key text`                 | `value jsonb`，按设置白名单校验类型                                                                                                                                                                        |
| `user_plugins`         | `user_id uuid, plugin_id text`           | `version text, enabled boolean, package_id uuid`；有效安装三者必填，删除后三者清空                                                                                                                         |
| `user_plugin_settings` | `user_id uuid, plugin_id text`           | `schema_hash text, config jsonb`，只放普通设置                                                                                                                                                             |
| `user_plugin_data`     | `user_id uuid, plugin_id text, key text` | `value jsonb`；JSON `null` 不等于删除                                                                                                                                                                      |
| `clipboard_history`    | `user_id uuid, id text`                  | `copied_at timestamptz, pinned boolean, text text, image_hash text, image_mime text, image_size_bytes integer, image_width integer, image_height integer, files jsonb, file_bytes bigint, evicted boolean` |
| `plugin_packages`      | `id uuid`                                | `plugin_id text, version text, sha256 text unique, size_bytes integer`                                                                                                                                     |
| `user_revisions`       | `user_id uuid`                           | `last_revision bigint`，同账号的写入共用一个版本序列                                                                                                                                                       |
| `user_devices`         | `user_id uuid, id uuid`                  | `name text, platform text, version text, last_seen_at timestamptz`                                                                                                                                         |
| `clipboard_uploads`    | `user_id uuid, id text`                  | `objects jsonb, bytes bigint, expires_at timestamptz`；只为限时上传授权，不是历史或备份                                                                                                                    |

- **`sync.feed` 是视图，不是表**：它把前六张表当前的记录（含删除标记）统一成同步接口可按账号、版本查询的格式。它不是操作日志，不另存一份数据，也不含 ZIP 文件。
- **插件包**：客户端把 ZIP 写入私有 `plugin-uploads`，函数验证用户、实际字节、摘要及清单后才绑定安装记录。`plugin-packages` 中相同字节只保留一份；相同插件和版本、不同字节可以并存。知道 SHA-256 不等于有下载权。新设备从自己的有效安装恢复，无需插件源，须在本机确认权限。卸载不影响其他用户。
- **剪贴板历史**：文本、图片元数据和有序文件清单在 `clipboard_history`，实际内容在私有桶 `workspace-clipboard`。文件只传文件名和完整快照，不传原路径、目录、HTML 或 RTF。多选整条上传或整条保留在本机，不生成缺文件的回贴记录。接收方逐个校验大小与 SHA-256，图片另验格式、尺寸。私有桶提供账号隔离，不是端到端加密。
- **设备**：`workspace_overview` 用当前会话更新本机名称、平台、Sol 版本及活动时间，返回本账号最近 50 台设备，本机排在首位。打开或刷新账号页不需要开启同步，也不会上传同步内容。设备与用量分别刷新：设备刷新不统计用量，用量刷新不更新设备活动。成功同步时仅定期报告本机活动。
- **用量与配额**：云端总用量另列有效记录、文件、图片、插件包和历史条数。进度条仅计算当前账号的有效剪贴板文件和图片，两者共用 1 GiB，单个不超过 10 MiB（存储桶可设得更低）。插件 ZIP 最多 128 MiB，不占剪贴板配额。上传先预检，提交时按账号加锁，复核实际对象大小及最新收藏状态。总量不足时，按复制时间从最旧的未收藏附件腾空间；回补未收藏旧记录不会挤掉更新的附件。只在可以腾够时清理云端副本，保留本机历史和原文件。平台拒绝上传或附件不完整时不清理旧记录。已退役的字节和过期的中断上传在后续剪贴板同步时通过 Storage API 回收；活跃上传临时字节不计入进度条，它不是项目账单。

## 本地验证

有 Docker 或 Podman 时，在 `server` 目录运行 `supabase start` 和 `supabase test db`。将 `supabase status` 中的本地公开密钥设为 `SOL_WORKSPACE_PUBLIC_KEY` 后运行 `node smoke.mjs`；若函数未启动，另开终端运行 `supabase functions serve`。冒烟测试只访问本机，使用两个账号验证六个同步域、并发写入、图片和插件包权限。
