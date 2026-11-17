export interface HeaderMenuItem {
  id?: string;
  label?: string;
  enabled?: boolean;
  checked?: boolean;
  shortcut?: string;
  separator?: boolean;
  children?: HeaderMenuItem[];
}

export interface HeaderMenuSetup {
  items: HeaderMenuItem[];
  english: boolean;
  theme: {
    snapshot: { appearance: string; reducedMotion: boolean };
    tokens: Record<string, string>;
  };
}
