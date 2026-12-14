export interface SocialStatus {
  initialized: boolean;
  unlocked: boolean;
  node_id: string | null;
  name: string | null;
  online: boolean;
}

export interface SocialMember {
  id: string;
  name: string;
}

export interface SocialConversation {
  id: string;
  kind: "direct" | "group";
  name: string;
  creator_id: string;
  members: SocialMember[];
  last_message_at: string | null;
}

export interface SocialContact {
  id: string;
  name: string;
  created_at: string;
}

export type SocialPayload =
  | { type: "hello" }
  | { type: "text"; text: string }
  | { type: "item"; item_kind: "note" | "canvas"; title: string; data: unknown }
  | { type: "file"; name: string; mime: string; data: string; file_id: string }
  | { type: "group_invite"; conversation_id: string; name: string; members: SocialMember[] }
  | { type: "group_key"; conversation_id: string; sender_id: string; session_key: string; version: number }
  | { type: "group_left"; conversation_id: string }
  | { type: "group_rotate"; conversation_id: string };

export interface SocialMessage {
  id: string;
  conversation_id: string;
  sender_id: string;
  mine: boolean;
  kind: "text" | "item" | "file" | "control";
  payload: SocialPayload;
  status: "pending" | "delivered" | "received";
  created_at: string;
}
