(function() {
	//#region ../../packages/sdk/dist/index.mjs
	/** 插件侧统一错误；宿主返回的脱敏错误由此重建。 */
	var SolError = class extends Error {
		code;
		details;
		constructor(code, message, details) {
			super(message);
			this.name = "SolError";
			this.code = code;
			this.details = details;
		}
	};
	function fromBridgeError(error) {
		return new SolError(error.code, error.message, error.details);
	}
	function cancelledError() {
		return new SolError("CANCELLED", "调用已取消");
	}
	function timeoutError() {
		return new SolError("TIMEOUT", "调用超时");
	}
	/** 不依赖 @tauri-apps/api：插件只需要宿主注入的内部 invoke。 */
	function resolveInvoke() {
		const internals = globalThis.__TAURI_INTERNALS__;
		return typeof internals?.invoke === "function" ? internals.invoke.bind(internals) : null;
	}
	/** QuickJS helper 由宿主注入同步桥；返回对象由宿主校验，不在此信任。 */
	function resolveScriptBridge() {
		const bridge = globalThis.__SOL_SCRIPT_BRIDGE__;
		return typeof bridge?.invoke === "function" ? bridge : null;
	}
	function isBridgeResponse(value) {
		if (typeof value !== "object" || value === null) return false;
		const candidate = value;
		return typeof candidate.requestId === "string" && typeof candidate.ok === "boolean";
	}
	function nextRequestId() {
		const crypto = globalThis.crypto;
		if (crypto && typeof crypto.randomUUID === "function") return crypto.randomUUID();
		return `req-${Date.now()}-${Math.random().toString(16).slice(2)}`;
	}
	var DEFAULT_TIMEOUT_MS = 15e3;
	/**
	* 宿主桥。身份由 Rust 依据实际 WebView/session 判定，
	* 这里的 pluginId 与 requestId 只用于路由，不构成凭据。
	*/
	var Bridge = class {
		inflight = /* @__PURE__ */ new Map();
		async call(method, params, options = {}) {
			const script = resolveScriptBridge();
			if (script) {
				if (options.signal?.aborted) throw cancelledError();
				const response = script.invoke({
					requestId: nextRequestId(),
					invocationId: options.invocationId,
					method,
					params: params ?? {}
				});
				if (!isBridgeResponse(response)) throw new SolError("INVALID_CONTEXT", "宿主桥返回了无效响应");
				if (!response.ok) throw response.error ? fromBridgeError(response.error) : new SolError("INVALID_CONTEXT", "宿主桥调用失败");
				return response.result ?? null;
			}
			const invoke = resolveInvoke();
			if (!invoke) throw new SolError("INVALID_CONTEXT", "当前环境不在 Sol 插件运行时中");
			if (options.signal?.aborted) throw cancelledError();
			const requestId = nextRequestId();
			const controller = new AbortController();
			this.inflight.set(requestId, controller);
			const abort = () => {
				controller.abort();
				this.cancel(requestId, options.invocationId);
			};
			options.signal?.addEventListener("abort", abort, { once: true });
			const timeoutMs = Math.max(1, Math.min(options.timeoutMs ?? DEFAULT_TIMEOUT_MS, 12e4));
			let timer;
			try {
				const response = await Promise.race([
					invoke("plugin_bridge", { request: {
						requestId,
						invocationId: options.invocationId,
						method,
						params: params ?? {}
					} }),
					new Promise((_resolve, reject) => {
						if (method === "ui.confirm") return;
						timer = setTimeout(() => {
							reject(timeoutError());
							controller.abort();
							this.cancel(requestId, options.invocationId);
						}, timeoutMs);
					}),
					new Promise((_resolve, reject) => {
						controller.signal.addEventListener("abort", () => reject(cancelledError()), { once: true });
					})
				]);
				if (!isBridgeResponse(response)) throw new SolError("INVALID_CONTEXT", "宿主桥返回了无效响应");
				if (!response.ok) throw response.error ? fromBridgeError(response.error) : new SolError("INVALID_CONTEXT", "宿主桥调用失败");
				return response.result ?? null;
			} finally {
				clearTimeout(timer);
				options.signal?.removeEventListener("abort", abort);
				this.inflight.delete(requestId);
			}
		}
		async cancel(requestId, invocationId) {
			if (resolveScriptBridge()) return;
			const invoke = resolveInvoke();
			if (!invoke) return;
			try {
				await invoke("plugin_bridge", { request: {
					requestId,
					invocationId,
					method: "cancel",
					params: {}
				} });
			} catch {}
		}
		get pending() {
			return this.inflight.size;
		}
	};
	var bridge = new Bridge();
	var SDK_VERSION = "0.1.0";
	function listen(listeners, callback) {
		listeners.add(callback);
		return () => {
			listeners.delete(callback);
		};
	}
	function sanitizeError(error) {
		if (error instanceof SolError) return {
			code: error.code,
			message: error.message,
			details: error.details
		};
		if (error instanceof Error) return {
			code: "INVALID_CONTEXT",
			message: error.message
		};
		return {
			code: "INVALID_CONTEXT",
			message: "插件处理失败"
		};
	}
	var Runtime = class {
		handlers = /* @__PURE__ */ new Map();
		enterListeners = /* @__PURE__ */ new Set();
		visibilityListeners = /* @__PURE__ */ new Set();
		presentationListeners = /* @__PURE__ */ new Set();
		leaveListeners = /* @__PURE__ */ new Set();
		disposeListeners = /* @__PURE__ */ new Set();
		settingsListeners = /* @__PURE__ */ new Set();
		themeListeners = /* @__PURE__ */ new Set();
		subInputListeners = /* @__PURE__ */ new Set();
		clipboardListeners = /* @__PURE__ */ new Set();
		completed = /* @__PURE__ */ new Set();
		active = null;
		readyPromise = null;
		register(handler, callback) {
			if (!handler || typeof callback !== "function") throw new SolError("INVALID_ARGUMENT", "handler 名称与回调不能为空");
			if (this.handlers.has(handler)) throw new SolError("CONFLICT", `handler ${handler} 已注册`);
			this.handlers.set(handler, callback);
			return () => {
				this.handlers.delete(handler);
			};
		}
		ready() {
			if (!this.readyPromise) this.readyPromise = bridge.call("commands.ready", {
				handlers: [...this.handlers.keys()],
				apiVersion: 2,
				sdkVersion: SDK_VERSION
			}).then(() => void 0).catch((error) => {
				this.readyPromise = null;
				throw error;
			});
			return this.readyPromise;
		}
		async complete(invocationId, data) {
			if (this.completed.has(invocationId)) return;
			this.completed.add(invocationId);
			await bridge.call("commands.complete", { data: data ?? null }, { invocationId });
		}
		async dispatch(payload) {
			switch (payload.type) {
				case "invoke":
					await this.runAction(payload.context);
					return;
				case "enter":
					this.startInvocation(payload.context);
					for (const callback of this.enterListeners) callback(toContextWithSignal(payload.context, this.active?.controller.signal));
					return;
				case "leave":
					this.abortActive();
					for (const callback of this.leaveListeners) callback(payload.reason);
					return;
				case "visibility":
					for (const callback of this.visibilityListeners) callback(payload.visible);
					return;
				case "presentation":
					for (const callback of this.presentationListeners) callback(payload.presentation);
					return;
				case "dispose":
					this.abortActive();
					for (const callback of this.disposeListeners) callback();
					return;
				case "settings-changed":
					for (const callback of this.settingsListeners) callback(payload.snapshot);
					return;
				case "theme":
					for (const callback of this.themeListeners) callback(payload.theme);
					return;
				case "sub-input":
					for (const callback of this.subInputListeners) callback(payload.event);
					return;
				case "clipboard-changed":
					for (const callback of this.clipboardListeners) callback();
					return;
			}
		}
		async runAction(payload) {
			this.startInvocation(payload);
			const handler = this.handlers.get(payload.handler ?? payload.commandCode);
			if (!handler) {
				this.completed.add(payload.invocationId);
				await bridge.call("commands.complete", { error: {
					code: "INVALID_CONTEXT",
					message: "handler 未注册"
				} }, { invocationId: payload.invocationId });
				return;
			}
			try {
				const data = (await handler(toContextWithSignal(payload, this.active?.controller.signal)))?.data;
				if (!this.completed.has(payload.invocationId)) {
					this.completed.add(payload.invocationId);
					await bridge.call("commands.complete", { data: data ?? null }, { invocationId: payload.invocationId });
				}
			} catch (error) {
				if (!this.completed.has(payload.invocationId)) {
					this.completed.add(payload.invocationId);
					await bridge.call("commands.complete", { error: sanitizeError(error) }, { invocationId: payload.invocationId }).catch(() => void 0);
				}
			}
		}
		startInvocation(payload) {
			const replaced = this.active !== null && this.active.invocationId !== payload.invocationId;
			this.abortActive();
			if (replaced) for (const callback of this.leaveListeners) callback("replaced");
			this.active = {
				invocationId: payload.invocationId,
				controller: new AbortController()
			};
		}
		abortActive() {
			this.active?.controller.abort();
			this.active = null;
		}
		onEnter(callback) {
			return listen(this.enterListeners, callback);
		}
		onVisibilityChange(callback) {
			return listen(this.visibilityListeners, callback);
		}
		onPresentationChange(callback) {
			return listen(this.presentationListeners, callback);
		}
		onLeave(callback) {
			return listen(this.leaveListeners, callback);
		}
		onDispose(callback) {
			return listen(this.disposeListeners, callback);
		}
		onSettingsChange(callback) {
			return listen(this.settingsListeners, callback);
		}
		onThemeChange(callback) {
			return listen(this.themeListeners, callback);
		}
		onSubInput(callback) {
			return listen(this.subInputListeners, callback);
		}
		onClipboardChange(callback) {
			return listen(this.clipboardListeners, callback);
		}
		get pendingCalls() {
			return bridge.pending;
		}
	};
	function toContextWithSignal(payload, signal) {
		return {
			...payload,
			signal: signal ?? new AbortController().signal
		};
	}
	var runtime = new Runtime();
	if (typeof window !== "undefined") window.__SOL_PLUGIN_DISPATCH__ = (payload) => {
		runtime.dispatch(payload);
	};
	else globalThis.__SOL_SCRIPT_DISPATCH__ = (payload) => runtime.dispatch(payload);
	function params(value) {
		return value;
	}
	function call(method, value, options) {
		return bridge.call(method, value ? params(value) : void 0, options);
	}
	function toBytes(value) {
		if (typeof value === "string") {
			const binary = atob(value);
			const bytes = new Uint8Array(binary.length);
			for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
			return bytes;
		}
		return /* @__PURE__ */ new Uint8Array();
	}
	function log(level, message, fields) {
		bridge.call("log.write", params({
			level,
			message,
			fields: fields ?? null
		})).catch(() => {});
	}
	var sol = {
		host: {
			getInfo: (options) => call("host.info", void 0, options),
			getCapabilities: (features, options) => call("host.capabilities", { features }, options),
			requestOsPermission: (feature, options) => call("host.request-os-permission", { feature }, options),
			onThemeChange: (callback) => runtime.onThemeChange(callback)
		},
		commands: {
			register: (handler, callback) => runtime.register(handler, callback),
			ready: () => runtime.ready(),
			open: (commandId, callArgs, options) => call("commands.open", {
				...callArgs,
				commandId
			}, options),
			call: (commandId, callArgs, options) => call("commands.call", {
				...callArgs,
				commandId
			}, options),
			complete: (invocationId) => call("commands.complete", { invocationId }, { invocationId })
		},
		lifecycle: {
			onEnter: (callback) => runtime.onEnter(callback),
			onVisibilityChange: (callback) => runtime.onVisibilityChange(callback),
			onPresentationChange: (callback) => runtime.onPresentationChange(callback),
			onLeave: (callback) => runtime.onLeave(callback),
			onDispose: (callback) => runtime.onDispose(callback)
		},
		ui: {
			setSubInput: (options) => call("ui.set-sub-input", { options }),
			onSubInput: (callback) => runtime.onSubInput(callback),
			toast: (options) => call("ui.toast", { options }),
			confirm: (options) => call("ui.confirm", { options })
		},
		window: {
			hide: () => call("window.hide"),
			show: () => call("window.show"),
			close: () => call("window.close"),
			detach: () => call("window.detach"),
			setAlwaysOnTop: (value) => call("window.set-always-on-top", { value }),
			pinImage: (assetId, options) => call("window.pin-image", { assetId }, options)
		},
		settings: {
			get: (options) => call("settings.get", void 0, options),
			set: (values, options) => call("settings.set", {
				values,
				expectedRevision: options.expectedRevision
			}, options),
			reset: (options) => call("settings.reset", { expectedRevision: options.expectedRevision }, options),
			onChange(callback) {
				return runtime.onSettingsChange((snapshot) => callback(snapshot));
			},
			hasSecret: (field, options) => call("settings.has-secret", { field }, options),
			setSecret: (field, value, options) => call("settings.set-secret", {
				field,
				value
			}, options),
			getSecret: (field, options) => call("settings.get-secret", { field }, options),
			removeSecret: (field, options) => call("settings.remove-secret", { field }, options)
		},
		storage: {
			get: (key, options) => call("storage.get", { key }, options),
			set: (key, value, options) => call("storage.set", {
				key,
				value
			}, options),
			remove: (key, options) => call("storage.remove", { key }, options),
			keys: (prefix, options) => call("storage.keys", { prefix: prefix ?? "" }, options)
		},
		icons: { resolve: (request, options) => call("icons.resolve", { request }, options) },
		assets: {
			info: (assetId, options) => call("assets.info", { assetId }, options),
			read: async (assetId, options) => toBytes(await call("assets.read", { assetId }, options)),
			getUrl: (assetId, options) => call("assets.get-url", { assetId }, options),
			createImage: (image, options) => call("assets.create-image", { image }, options),
			editImage: (assetId, edit, options) => call("assets.edit-image", {
				assetId,
				edit
			}, options),
			retain: (assetId) => call("assets.retain", { assetId }),
			release: (assetId) => call("assets.release", { assetId }),
			export: (assetId, exportOptions, options) => call("assets.export", {
				assetId,
				exportOptions
			}, options)
		},
		clipboard: {
			read: (options) => call("clipboard.read", void 0, options),
			write: (content, options) => call("clipboard.write", { content }, options),
			writeText: (text, options) => call("clipboard.write-text", { text }, options),
			writeImage: (assetId, options) => call("clipboard.write-image", { assetId }, options),
			writePaths: (items, options) => call("clipboard.write-paths", { items }, options),
			onChange: (callback) => runtime.onClipboardChange(callback),
			paste: (itemId, options) => call("clipboard.paste", { itemId }, options),
			history: {
				list: (query, options) => call("clipboard.history.list", { query: query ?? {} }, options),
				get: (itemId, options) => call("clipboard.history.get", { itemId }, options),
				remove: (itemIds, options) => call("clipboard.history.remove", { itemIds }, options),
				pin: (itemId, pinned, options) => call("clipboard.history.pin", {
					itemId,
					pinned
				}, options),
				onChange: (callback) => runtime.onClipboardChange(callback)
			}
		},
		network: {
			interfaces: (options) => call("network.interfaces", void 0, options),
			getLocalIp: (selection, options) => call("network.get-local-ip", { selection: selection ?? {} }, options)
		},
		browser: { open: (url, options) => call("browser.open", { url }, options) },
		http: { request: (request, options) => call("http.request", { request }, options) },
		process: {
			list: (query, options) => call("process.list", { query: query ?? {} }, options),
			terminate: (process, mode, options) => call("process.terminate", {
				process,
				mode: mode ?? "graceful"
			}, options)
		},
		system: { run: (action, options) => call("system.run", { action }, options) },
		screen: {
			sources: (options) => call("screen.sources", void 0, options),
			select: (mode, options) => call("screen.select", { mode }, options),
			capture: (capture, options) => call("screen.capture", { capture }, options),
			pickColor: (assetId, point, options) => call("screen.pick-color", {
				assetId,
				point
			}, options),
			scroll: {
				start: (capture, options) => call("screen.scroll.start", { capture }, options),
				get: (taskId, options) => call("screen.scroll.get", { taskId }, options),
				finish: (taskId, options) => call("screen.scroll.finish", { taskId }, options),
				cancel: (taskId) => call("screen.scroll.cancel", { taskId }),
				onProgress: () => () => void 0
			},
			record: {
				devices: (options) => call("screen.record.devices", void 0, options),
				start: (recording, options) => call("screen.record.start", { recording }, options),
				getCurrent: (options) => call("screen.record.get-current", void 0, options),
				get: (taskId, options) => call("screen.record.get", { taskId }, options),
				setAudio: (taskId, tracks) => call("screen.record.set-audio", {
					taskId,
					tracks
				}),
				setAnnotations: (taskId, annotations) => call("screen.record.set-annotations", {
					taskId,
					annotations
				}),
				pause: (taskId) => call("screen.record.pause", { taskId }),
				resume: (taskId) => call("screen.record.resume", { taskId }),
				stop: (taskId, options) => call("screen.record.stop", { taskId }, options),
				cancel: (taskId) => call("screen.record.cancel", { taskId }),
				onProgress: () => () => void 0
			}
		},
		ocr: { recognize: (assetId, ocr, options) => call("ocr.recognize", {
			assetId,
			options: ocr ?? {}
		}, options) },
		log: {
			debug: (message, fields) => log("debug", message, fields),
			info: (message, fields) => log("info", message, fields),
			warn: (message, fields) => log("warn", message, fields),
			error: (message, fields) => log("error", message, fields)
		}
	};
	//#endregion
	//#region src/index.ts
	function text(context) {
		const args = context.args;
		if (args && typeof args === "object" && !Array.isArray(args) && typeof args.text === "string") return args.text;
		return context.input?.kind === "text" ? context.input.text : context.query || "你好，Sol Demo";
	}
	async function echo(context) {
		const value = text(context);
		const length = Array.from(value).length;
		const settings = await sol.settings.get();
		const greeting = typeof settings.values.greeting === "string" ? settings.values.greeting : "你好";
		await sol.storage.set("last-action", {
			text: value,
			length
		});
		await sol.ui.toast({
			message: `${greeting}：${value}`,
			tone: "success"
		});
		return { data: {
			text: value,
			length
		} };
	}
	sol.commands.register("echo", echo);
	sol.commands.register("summary", async (context) => {
		const value = text(context);
		const length = Array.from(value).length;
		await sol.ui.toast({
			message: `文本共 ${length} 个字符`,
			tone: "success"
		});
		return { data: {
			text: value,
			length
		} };
	});
	sol.commands.register("keep", async (context) => {
		const value = text(context);
		const length = Array.from(value).length;
		await sol.ui.toast({
			message: `保留搜索：${value}`,
			tone: "success"
		});
		return { data: {
			text: value,
			length
		} };
	});
	sol.commands.register("copy", async (context) => {
		const value = text(context);
		await sol.clipboard.writeText(value, {
			invocationId: context.invocationId,
			signal: context.signal
		});
		return { data: { text: value } };
	});
	sol.commands.register("fail", () => {
		throw new Error("Demo 主动触发错误：宿主应提示失败并继续响应。");
	});
	sol.commands.ready().catch((error) => {
		sol.log.error("script demo 握手失败", { message: error instanceof Error ? error.message : String(error) });
	});
	//#endregion
})();
