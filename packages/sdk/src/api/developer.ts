import type { CallOptions, PluginProjectOptions, ManifestDiagnostic } from "@sol/core";
import { call } from "../core/bridge.js";

export interface DeveloperAPI {
  createProject(project: PluginProjectOptions, options: CallOptions): Promise<void>;
  register(rootToken: string, origin: string | null, options: CallOptions): Promise<string>;
  validate(rootToken: string, options: CallOptions): Promise<ManifestDiagnostic[]>;
  package(rootToken: string, destinationToken: string, options: CallOptions): Promise<string>;
  reload(pluginId: string, options: CallOptions): Promise<void>;
}

export const developer: DeveloperAPI = {
  createProject: (project, options) => call("developer.createProject", { project }, options),
  register: (rootToken, origin, options) =>
    call("developer.register", { rootToken, origin }, options),
  validate: (rootToken, options) => call("developer.validate", { rootToken }, options),
  package: (rootToken, destinationToken, options) =>
    call("developer.package", { rootToken, destinationToken }, options),
  reload: (pluginId, options) => call("developer.reload", { pluginId }, options),
};
