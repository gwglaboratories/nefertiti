export interface LiveKitTokenResponse {
  success: boolean;
  serverUrl: string;
  room: string;
  token: string;
  error?: string;
}

export async function fetchLiveKitToken(roomName?: string): Promise<LiveKitTokenResponse> {
  const token = localStorage.getItem("token") || "";
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
  };
  if (token) {
    headers["Authorization"] = `Bearer ${token}`;
  }

  const response = await fetch("/api/livekit/token", {
    method: "POST",
    headers,
    body: JSON.stringify({ room: roomName }),
  });

  if (!response.ok) {
    throw new Error(`Failed to fetch LiveKit token: ${response.statusText}`);
  }

  return await response.json();
}
