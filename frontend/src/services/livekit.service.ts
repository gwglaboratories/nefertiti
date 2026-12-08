import { MlkemService } from "./mlkem.service";

export interface LiveKitTokenResponse {
  success: boolean;
  serverUrl: string;
  room: string;
  token: string;
  error?: string;
}

export async function fetchLiveKitToken(roomName?: string): Promise<LiveKitTokenResponse> {
  const data = await MlkemService.sendEncryptedApiRequest("/api/livekit/token", {
    room: roomName,
  });
  return data as LiveKitTokenResponse;
}
