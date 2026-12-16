import type {
  CallOptions,
  ManifestDiagnostic,
  PluginPackageResult,
  PluginProjectInfo,
  PluginProjectOptions,
  PluginProjectPatch,
} from "@sol/core";
import { call } from "../core/bridge.js";

export interface DeveloperAPI {
  createProject(project: PluginProjectOptions, options?: CallOptions): Promise<PluginProjectInfo>;
  projectInfo(root: string, options?: CallOptions): Promise<PluginProjectInfo>;
  updateProject(
    root: string,
    patch: PluginProjectPatch,
    options?: CallOptions,
  ): Promise<PluginProjectInfo>;
  register(root: string, origin: string | null, options?: CallOptions): Promise<string>;
  reload(pluginId: string, options?: CallOptions): Promise<void>;
  open(pluginId: string, options?: CallOptions): Promise<void>;
  stop(pluginId: string, options?: CallOptions): Promise<void>;
  validate(root: string, options?: CallOptions): Promise<ManifestDiagnostic[]>;
  package(
    root: string,
    destinationToken: string,
    options?: CallOptions,
  ): Promise<PluginPackageResult>;
  reveal(root: string, options?: CallOptions): Promise<void>;
}

export const developer: DeveloperAPI = {
  createProject: (project, options) => call("developer.createProject", { project }, options),
  projectInfo: (root, options) => call("developer.projectInfo", { root }, options),
  updateProject: (root, patch, options) =>
    call("developer.updateProject", { root, patch }, options),
  register: (root, origin, options) => call("developer.register", { root, origin }, options),
  reload: (pluginId, options) => call("developer.reload", { pluginId }, options),
  open: (pluginId, options) => call<void>("developer.open", { pluginId }, options),
  stop: (pluginId, options) => call("developer.stop", { pluginId }, options),
  validate: (root, options) => call("developer.validate", { root }, options),
  package: (root, destinationToken, options) =>
    call("developer.package", { root, destinationToken }, options),
  reveal: (root, options) => call("developer.reveal", { root }, options),
};
