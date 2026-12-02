export type AgentRole = 'user' | 'assistant' | 'system' | 'research' | 'pending';

export interface Message {
  id: string;
  role: AgentRole;
  content: string;
  tier?: string;
  researchId?: string;
  agentName?: string;
  isConfirmation?: boolean;
  originalContent?: string;
  artifacts?: Array<{
    name: string;
    data: string;
    mediaType: string;
    url?: string;
  }>;
  timestamp: string;
}

export interface Agent {
  name: string;
  description: string;
  url: string;
  status: 'online' | 'offline';
}

export interface StreamEvent {
  type: 'token' | 'done' | 'artifact' | 'error';
  content?: string;
  tier?: string;
  researchId?: string;
  agentName?: string;
  error?: string;
}

export interface ConversationSession {
  id: string;
  title: string;
  updatedAt: number;
  projectId?: string;
}

