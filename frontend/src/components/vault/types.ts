import type { Id } from "@/lib/types";

export interface VaultStatus {
  initialized: boolean;
  unlocked: boolean;
}

export interface VaultEntryView {
  id: Id;
  title: string;
  username: string;
  url: string;
  tags: string[];
  favorite: boolean;
  updated_at: string;
}

export interface VaultEntry extends VaultEntryView {
  password: string;
  notes: string;
  created_at: string;
}

export interface PasswordOptions {
  length: number;
  upper: boolean;
  lower: boolean;
  digits: boolean;
  symbols: boolean;
}

export interface PasswordStrength {
  score: number;
  label: string;
}
