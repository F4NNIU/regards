# 撰写窗口：收件人地址跨栏拖拽（需求与重构指引）

本文描述桌面端撰写窗口里，收件人 chip 在 **To / Cc / Bcc** 三栏之间移动、同栏重排的完整需求，以及现实现的关键约束。**重点在第 5 节**：这个功能在平台适配中踩过三个坑，重构时若不知道原因，极容易重蹈覆辙。

---

## 1. 背景与目标

撰写邮件时，用户经常需要把某个收件人从 To 移到 Cc 或 Bcc。在本次改动之前，唯一的办法是删除 chip 再重新输入地址，会丢失已选好的联系人和显示名。

目标是让地址 chip 可以像现代邮件客户端一样，用鼠标在三个地址栏之间自由移动，并提供等价的键盘操作。

**约束**：只改前端。地址栏的文本（`Name <address>, …`）始终是唯一数据源，草稿保存、IPC、daemon、协议、版本号均不涉及。

---

## 2. 术语

| 术语 | 含义 |
|---|---|
| chip | 地址栏里一个已确认的收件人，显示为姓名或地址 + 一个 × 删除按钮 |
| field / 栏 | To、Cc、Bcc 三者之一，内部标识 `to` / `cc` / `bcc` |
| identity | chip 的身份键，见 `recipientKey()`：优先用小写地址，无地址时用姓名或格式化文本 |
| ghost | 拖拽期间跟随鼠标的一个浮层元素，视觉上就是被拖的 chip |
| drop target / 落点 | 目标栏 + 插入下标，决定松手后 chip 插到哪 two 个 chip 之间 |

---

## 3. 功能需求（用户可见行为）

### 3.1 拖拽移动
- 按住 chip 并移动超过 **5px** 才启动拖拽。低于阈值保持为点击 / 双击，不能破坏原有的双击编辑与 × 删除。
- 三栏互为来源和目标：To→Cc、To→Bcc、Cc→To、Bcc→To 等任意组合。
- 拖拽期间显示一个跟随鼠标的 ghost 影子；目标栏整体高亮，并显示一条插入线指示落点。
- 松手即**移动**（来源栏删除），不是复制。取消（拖到窗口外、按 Esc）不动任何字段。
- 同栏内可重排：把 chip 放到本栏的另一个位置。

### 3.2 Cc / Bcc 展开
- 拖拽一旦开始，Cc / Bcc 自动展开，保证所有目标可见。
- 拖拽结束（完成或取消）后**保持展开**，不恢复折叠。

### 3.3 键盘等价操作
- 焦点在某个 chip 上时，`Mod+←` / `Mod+→` 把它移到上一栏 / 下一栏（`Mod` = macOS 的 ⌘、其他平台的 Ctrl）。
- 三栏按 `to → cc → bcc` 排列，到两端不循环。
- 快捷键不可与撰写窗口已有的 Escape（关闭窗口）等冲突。

### 3.4 边界规则（已确定的产品决策）
1. **重复地址**：目标栏已有同 identity 的收件人时，来源栏仍删除该 chip，目标栏不新增 —— 净效果是一份。
2. **未提交文本**：拖放触发时，字段里正在输入、尚未成 chip 的文本按既有语义直接变成 chip 参与移动（与"离开字段时文本自动成 chip"一致），不引入保留输入态的特殊分支。
3. **无效地址**：无效地址 chip 同样可拖、可移动。
4. **发送中锁定**：邮件正在发送（`draft.sending` 或 `busy`）时，禁止启动拖拽。
5. **文件拖放共存**：系统文件拖入仍作为附件处理，不能被识别为 chip 拖拽；反过来 chip 拖拽也不能触发"Drop to attach"遮罩或附件逻辑。

### 3.5 保留的既有交互（不得回归）
- Enter / Tab 接受补全建议；逗号、分号、完整地址后的空格成 chip。
- Backspace（无输入时）编辑 / 删除最后一个 chip；方向键在 chip 间移动；Delete 删除；Enter / 双击重新编辑。
- Shift+Delete 或 × 停止推荐某联系人。
- 粘贴列表（逗号 / 换行 / 制表符分隔）成多个 chip。

---

## 4. 非目标（本次不做）

- 从自动补全建议项直接拖入某栏。
- 触屏长按拖动（当前基于 Pointer Events，触屏行为未专门保证）。
- 跨撰写窗口拖动地址。
- 按住修饰键复制（只做移动）。

---

## 5. 关键设计决策与已知陷阱 ★

**这是重构时最需要保留的知识。以下每一条都对应一个真实出现过的 bug。**

### 5.1 为什么不用 HTML5 Drag and Drop（`draggable` / `dragstart` / `drop`）
最初的方案用原生 HTML5 DnD + 自定义 MIME（`application/x-regards-recipient`），浏览器预览里一切正常，但**编译后的 Tauri / WKWebView 里完全失效**：目标栏不高亮、放不进去，鼠标还显示"+"号。

根因：Tauri 的 Wry 原生 drag-drop handler 会接管所有拖拽并无条件返回 `true`。macOS 上 Wry 直接返回 `NSDragOperation::Copy`（就是那个"+"光标），DOM 的 `dragover` / `drop` 事件根本到不了页面。浏览器预览没有 Wry 这一层，所以正常。

**结论**：chip 拖拽必须用 Pointer Events（`pointerdown` / `pointermove` / `pointerup`）自己实现，不创建原生 drag session，这样平台层不会介入。

### 5.2 为什么用 Pointer Events 而不是只靠 `dataTransfer.types` 区分
既然 chip 拖拽不再产生原生 drag session，自定义 MIME 在编译版里也就用不上了。身份与意图通过结构化对象（`RecipientDrag`）在组件间传递，不依赖剪贴板 / dataTransfer。

### 5.3 为什么 ghost 的位置不能放在 `requestAnimationFrame` 里
一次重构把 ghost 的位置更新放进了 rAF 回调，结果编译版里 chip 能正常跨栏移动，但影子停在起点不动。

根因：WKWebView 在拖拽期间会节流动画帧，rAF 回调不一定按时执行。影子只在帧回调里更新，就"冻"在了起点；而落点因为松手时会同步补算一次所以仍然正确 —— 这个"功能正常"掩盖了影子的问题。

**结论**：**每次 `pointermove` 同步更新 ghost 的 `transform`**；rAF 节流只用于读布局的落点解析（`elementFromPoint` / `getBoundingClientRect`），因为那部分频繁调用会抖动布局。

### 5.4 空路径事件必须过滤（文件拖放冲突）
Wry / WKWebView 会把 webview 内部拖拽（chip、文字选区）也上报给 Tauri 的拖放回调，但此时粘贴板里没有文件名，路径列表为空。原实现无条件发 `files_drag=true` 和 `files_dropped`，于是拖 chip 时会同时弹出附件遮罩、触发一次空的附件处理。

**结论**：Rust 侧 `drops.rs` 用 `has_files(paths)` 判定，`Enter` 只在有路径时才发 `files_drag=true`，`Drop` 遇到空路径直接返回。前端 `Composer` 也忽略 `files.length === 0` 的 `files_dropped` 载荷作为二次防御。

### 5.5 拖拽状态必须可靠清理（新 chip 变暗的 bug）
早期把"正在拖第几个 chip"按下标存在各栏自己的 state 里，只靠被拖 chip 的 `dragend` 清理。跨栏放下后，源 chip 被卸载，原生 `dragend` 派发到已脱离 DOM 的节点，React 的委托监听收不到 → 源栏状态残留 → 用户随后输入的新 chip 恰好是那个下标，命中 `.dragging` 的半透明样式，显示为暗色。

**结论**：不要用下标存全局拖拽状态。现在拖拽由 `useRecipientDrag()` 单点持有会话，来源栏的高亮由 `activeDrag` 的 identity 匹配驱动，不再按下标；会话 `dispose()` 统一清理影子、监听与高亮，并完成即卸载，不会残留。会话放在 hook 里而不是 Composer 里，是为了让"同时只有一个会话、卸载必清"由生命周期保证，而不是靠调用纪律。

### 5.6 落点命中用 `elementsFromPoint`，窗口拖拽区要显式排除
`elementFromPoint` 只给最上面那一个元素：影子、建议列表、`Cc` 标签任何一层挡住就解析失败。改用 `document.elementsFromPoint()` 取整个元素栈，跳过 `[data-drag-ghost]`，再取第一个能解析成地址栏的元素；落在标签或行尾空白上也归到同一栏。

`data-tauri-drag-region` 在 Tauri 2.12 是**带取值**的（`tauri/src/window/scripts/drag.js`）：裸属性 / `"true"` = 只有直接点它自己才拖窗口，`"deep"` = 子树内任意位置都拖，`"false"` = 在此阻断并阻断祖先。地址行现在不在任何拖拽区里（`ComposerWindow` 的 `drag-band` 是独立定位的兄弟节点），仍给 `.address-line` 标 `="false"` 作防御：将来若有人把头部和字段一起包进 `deep` 区域，拖 chip 不会变成拖窗口。

---

## 6. 架构与模块职责

```
AddressInput.tsx      交互层：chip 上的 pointerdown、阈值判定、键盘快捷键、视觉状态
        │ onDragBegin(drag, chip, event)
        ▼
useRecipientDrag.ts   会话层（React）：ghost 克隆、唯一会话、落点 → 一次 onDrop、卸载清理
        │ recipientDragSession({...})
        ▼
recipientDrag.ts      纯 DOM：fieldAt / dropIndexAt / sameDrop、会话（同步 ghost、rAF 落点、Esc、清理）
        │
        ▼
recipientMoves.ts     数据层：moveRecipient() 纯函数，产出更新后的两栏文本
```

| 文件 | 职责 |
|---|---|
| `apps/desktop/src/recipientMoves.ts` | 类型 `RecipientField` / `RecipientFields` / `RecipientDrag`、`recipientKey()`、纯函数 `moveRecipient()`。`RECIPIENT_ORDER` 定义键盘移动顺序。 |
| `apps/desktop/src/recipientDrag.ts` | `fieldAt()`（`elementsFromPoint`）/ `dropIndexAt()`（按行分组）解析落点；`sameDrop()` 比较落点；`recipientDragSession()` 管理一次拖拽（同步更新影子、按帧节流落点、自管 window 监听与清理）。 |
| `apps/desktop/src/useRecipientDrag.ts` | `activeDrag` / `dropTarget` + `begin()`：克隆 ghost、开一次会话、把落点交给 `onDrop`；卸载时 `dispose()`。 |
| `apps/desktop/src/AddressInput.tsx` | `pickUp()`：左键、非 × 按钮、移动超过 5px 才调 `onDragBegin`。`chipKeys()`：`Mod+←/→` 键盘移动。按 `activeDrag` 渲染 `.dragging` / `.drop-target` / 插入线。 |
| `apps/desktop/src/Composer.tsx` | 用 `useRecipientDrag()`；`move()` 一次 `setFields` 原子更新三栏、`moveRecipient()` 返回 `null` 时什么都不做；起拖与键盘移动都 `setCopies(true)`；键盘移动后 rAF 里把焦点交回同一个人；aria-live 播报。 |
| `apps/desktop/src/styles.css` | `.address-chip` 的 `cursor: grab` / `touch-action: none` / `user-select: none` / `-webkit-user-drag: none`、`.dragging` 半透明、`.ghost` 固定定位跟随、`.drop-target` 高亮与插入线。只改颜色 / 描边 / 伪元素，**不改变 `.address-line` 高度**，避免布局跳动。 |
| `apps/desktop/src/i18n-fr.ts`、`i18n-zh-CN.ts` | 播报文案 `"{person} moved to {field}."`。两张表的键集合必须一致（有测试强制校验）。 |
| `apps/desktop/src-tauri/src/drops.rs` | `has_files()` 过滤空路径事件，避免与 chip 拖拽冲突。 |

---

## 7. 接口与数据契约

```ts
// recipientMoves.ts
type RecipientField = "to" | "cc" | "bcc";
type RecipientFields = Record<RecipientField, string>;
interface RecipientDrag {
  from: RecipientField;
  identity: string;   // recipientKey(person)
}
function recipientKey(person: Person): string;
function moveRecipient(fields, drag, to, index?): RecipientFields | null;

// recipientDrag.ts
interface RecipientDrop { field: RecipientField; index: number }
interface RecipientDragSession {
  move(event: PointerEvent): void;
  up(event: PointerEvent): void;
  dispose(): void;                     // Esc / pointercancel / blur 也走这里
}
function recipientDragSession({
  pointerId, start, ghost, grab, targetAt, onTarget, onDrop, onEnd,
  raf?, caf?,   // 可注入，便于测试模拟帧节流
}): RecipientDragSession;
```

**数据流**：`AddressInput` 报告 `RecipientDrag` → `useRecipientDrag` 开会话 → 落点为 `{field, index}` → 松手调 `moveRecipient()` → 返回新的两栏文本 → 一次 `setFields` → 触发既有 800ms 自动保存。

**关键不变量**：
- `moveRecipient` 用 `parseRecipients` 解析整栏文本（未提交文本自然成 chip），来源栏只删一个匹配项，目标栏按 identity 去重。
- `moveRecipient` 返回 `null` 表示"没有变化"（原地放下、键盘同栏）：`Composer` 既不 `setFields` 也不播报，因此不触发自动保存、不重渲染。
- 一次拖拽只产生一次 `setFields`，避免两次更新触发两次自动保存。
- `recipientDragSession` 自己挂载 / 卸载 window 监听，`dispose()` 幂等；`pointercancel` 与 `window.blur` 都是取消，不落子。
- `index` 是 `[data-chip-index]` 的序号，等于 `parseRecipients(该栏已提交部分)` 的下标；目标栏若有未提交文本，它在 `parseRecipients(整栏文本)` 里正好排在最后，所以两者下标一致。

---

## 8. 测试策略

| 文件 | 覆盖 |
|---|---|
| `recipientMoves.test.ts` | 跨栏四方向、同栏向左 / 向右（专测 `index-1`）、原地放下返回 null、目标已有同地址（净效果一份）、未提交文本成 chip、无效地址 chip、identity 不存在返回 null、`index` 越界钳制。 |
| `recipientDrag.test.ts` | `dropIndexAt`（单行、换行两行、行间空隙、第一个之前、最后一个之后、空栏）、`sameDrop`、`fieldAt`（跳过影子、标签归属、栏外）；会话：**注入永不回调的 rAF，断言 `move()` 后 ghost 的 transform 已更新**（5.3 的回归）、松手同步补算落点、`pointercancel` 不落子、Esc 取消且 `defaultPrevented`、`dispose` 幂等、dispose 后忽略事件。 |
| `AddressInput.screen.test.tsx` | 3px 不启动 / 8px 启动、× 上按下不启动、右键不启动、`movable=false` 不启动、`Mod+←/→` 调 `onMove` 且两端不循环、普通 `←/→` 仍移动焦点、双击仍进编辑、`activeDrag` 命中时渲染 `.dragging` / `.drop-before` / `.drop-after`。 |
| `useRecipientDrag.test.tsx` | 小 harness：`begin` 后 ghost 已在 body 且带 `transform`、克隆体没有 ×、`movable=false` 不开始；松手或卸载后 ghost 与 `body` 的类都没了。 |
| `drops.rs` 的 `#[cfg(test)]` | `only_a_drag_with_paths_carries_files`：空路径判定为非文件拖放、含路径判定为文件拖放。 |

jsdom 27 有真的 `PointerEvent`，但没有 `elementsFromPoint`（测试里注入）也没有布局（`getBoundingClientRect` 全零，测试里逐 chip 替换）。**DOM 层测试只能覆盖事件逻辑，真实拖拽手感和 WKWebView 行为必须真机验证。**

---

## 9. 验收清单（重构后逐项确认）

**编译版（Tauri dev / macOS WKWebView）手工验收：**
- [ ] To→Bcc、Bcc→To 等任意跨栏移动，ghost 实时跟随鼠标，光标不再是"+"
- [ ] 目标栏高亮 + 插入线正确，松手落到预期位置
- [ ] 折叠状态下拖 chip，Cc/Bcc 自动展开，结束后保持展开
- [ ] 同栏重排、重复地址（净效果一份）、未提交文本、无效地址 chip
- [ ] 点击、双击编辑、× 删除、键盘 `Mod+←/→` 均不回归；键盘移动后焦点在同一个人身上
- [ ] 拖动后新输入的 chip 是正常颜色（不变暗）
- [ ] 拖 chip 不出现"Drop to attach"遮罩；文件拖到正文仍作为附件 / 内联图片
- [ ] 发送中不能拖拽；Esc 取消拖拽且不会关闭撰写窗口；拖到窗口外松手无残留
- [ ] 按住 chip 拖动，窗口不位移

**自动化门槛：**
- [ ] `npm test`、`npm run typecheck`、`npm run build` 通过
- [ ] `cargo test -p regards-desktop drops::tests` 通过

---

## 10. 相关历史与上游

- 本地实现分四个提交：`1058536f`（初始功能）→ `c1e7833c`（空路径过滤）→ `03fb0bec`（Pointer Events 重写）→ `de18252d`（ghost 跟随修复）。
- 本实现从 `main` 重写（分支 `feat/recipient-drag-rewrite`），不是在那条分支上重构：平台结论（第 5 节）保留，代码按第 6 节的分层重新落地。
- 已向上游 `lucienPochon/regards` 提交功能建议 issue #366（仅建议，无代码）。若上游采纳并自行实现，需特别注意第 5 节的平台陷阱。
