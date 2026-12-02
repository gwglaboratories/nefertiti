import type { VaultPayload, CredentialItem, Project } from '../types/credential.types';
import { MlkemService } from './mlkem.service';

export class VaultwardenSyncService {
  /**
   * Sync decrypted vault payload (Projects & Credentials) to Backend Vaultwarden Sync Endpoint.
   * Encrypts request payload using AES-256-GCM bound to ML-KEM post-quantum key session.
   */
  public static async syncVaultToVaultwarden(
    payload: VaultPayload,
    deletedCredentialIds?: string[],
    deletedProjectIds?: string[]
  ): Promise<{ success: boolean; syncedFolders: number; syncedCiphers: number }> {
    try {
      // Map VaultPayload to backend structure
      const projects = payload.projects.map(p => ({
        id: p.id,
        name: p.name,
      }));

      const credentials = payload.items.map(item => {
        let projectId: string | undefined = item.projectId;
        if (!projectId && payload.projects) {
          for (const proj of payload.projects) {
            if (proj.credentialIds && proj.credentialIds.includes(item.id)) {
              projectId = proj.id;
              break;
            }
          }
        }

        return {
          id: item.id,
          title: item.title,
          username: item.username,
          password: item.password,
          url: item.websiteUrl,
          notes: item.notes,
          projectId: projectId,
          apiKey: item.apiKey,
          secretKey: item.apiSecret,
          customFields: item.customFields,
        };
      });

      const syncPayload = {
        projects,
        credentials,
        deletedCredentialIds: deletedCredentialIds || [],
        deletedProjectIds: deletedProjectIds || [],
      };

      // Strictly use Post-Quantum Encrypted WebSocket Sync (/ws/mlkem)
      const wsResData = await MlkemService.sendEncryptedWsVaultSync(syncPayload);
      return {
        success: wsResData.success ?? true,
        syncedFolders: wsResData.synced_folders ?? 0,
        syncedCiphers: wsResData.synced_ciphers ?? 0,
      };
    } catch (err) {
      console.error('Vaultwarden backend sync error:', err);
      return { success: false, syncedFolders: 0, syncedCiphers: 0 };
    }
  }

  /**
   * Pull remote projects and credentials from Vaultwarden via Backend ML-KEM post-quantum endpoint.
   */
  public static async pullVaultwardenToLocal(): Promise<VaultPayload | null> {
    try {
      // Strictly use Post-Quantum Encrypted WebSocket Pull (/ws/mlkem)
      const rawData = await MlkemService.sendEncryptedWsVaultSync({ event: 'pull_vault' });

      if (!rawData || rawData.error) {
        return null;
      }

      const remoteProjectsRaw = rawData.projects || [];
      const remoteCredentialsRaw = rawData.credentials || [];
      const now = Date.now();

      const projects: Project[] = remoteProjectsRaw.map((rp: any) => ({
        id: rp.id,
        name: rp.name,
        description: '',
        credentialIds: [],
        color: '#d4af37',
        createdAt: now,
        updatedAt: now,
      }));

      const items: CredentialItem[] = remoteCredentialsRaw.map((rc: any) => ({
        id: rc.id || window.crypto.randomUUID(),
        type: rc.apiKey ? 'api_key' : 'site',
        title: rc.title || 'Untitled',
        category: 'General',
        projectId: rc.projectId || undefined,
        websiteUrl: rc.url || undefined,
        username: rc.username || undefined,
        password: rc.password || undefined,
        apiKey: rc.apiKey || undefined,
        apiSecret: rc.secretKey || undefined,
        customFields: rc.customFields || undefined,
        notes: rc.notes || undefined,
        createdAt: now,
        updatedAt: now,
      }));

      // Associate credential IDs with project.credentialIds
      for (const item of items) {
        if (item.projectId) {
          const proj = projects.find(p => p.id === item.projectId);
          if (proj && !proj.credentialIds.includes(item.id)) {
            proj.credentialIds.push(item.id);
          }
        }
      }

      return { items, projects };
    } catch (err) {
      console.error('Vaultwarden pull error:', err);
      return null;
    }
  }

  /**
   * Merge remote VaultPayload with local VaultPayload without destroying local state.
   */
  public static mergeVaultPayloads(local: VaultPayload, remote: VaultPayload): VaultPayload {
    // Map to track remote project ID -> local project ID mapping when matched by name/ID
    const remoteToLocalProjIdMap = new Map<string, string>();

    const mergedProjectsMap = new Map<string, Project>();
    for (const p of local.projects) {
      mergedProjectsMap.set(p.id, p);
      mergedProjectsMap.set(`name:${p.name.toLowerCase()}`, p);
    }

    const finalProjects: Project[] = local.projects.map(p => ({
      ...p,
      credentialIds: [...(p.credentialIds || [])]
    }));

    for (const rProj of remote.projects) {
      const existingById = mergedProjectsMap.get(rProj.id);
      const existingByName = mergedProjectsMap.get(`name:${rProj.name.toLowerCase()}`);
      const targetProj = existingById || existingByName;

      if (targetProj) {
        // Map remote folder ID to the target local project ID
        remoteToLocalProjIdMap.set(rProj.id, targetProj.id);
        
        // Find project in finalProjects and merge any new credential IDs
        const finalP = finalProjects.find(fp => fp.id === targetProj.id);
        if (finalP && rProj.credentialIds) {
          for (const cid of rProj.credentialIds) {
            if (!finalP.credentialIds.includes(cid)) {
              finalP.credentialIds.push(cid);
            }
          }
        }
      } else {
        finalProjects.push({
          ...rProj,
          credentialIds: [...(rProj.credentialIds || [])]
        });
        remoteToLocalProjIdMap.set(rProj.id, rProj.id);
      }
    }

    const mergedItemsMap = new Map<string, CredentialItem>();
    for (const item of local.items) {
      mergedItemsMap.set(item.id, item);
      if (item.title) {
        mergedItemsMap.set(`title:${item.title.toLowerCase()}`, item);
      }
    }

    const finalItems: CredentialItem[] = [...local.items];
    for (const rItem of remote.items) {
      const existingById = mergedItemsMap.get(rItem.id);
      const existingByTitle = rItem.title ? mergedItemsMap.get(`title:${rItem.title.toLowerCase()}`) : undefined;
      const targetItem = existingById || existingByTitle;

      // Determine resolved projectId
      let resolvedProjId = rItem.projectId;
      if (resolvedProjId && remoteToLocalProjIdMap.has(resolvedProjId)) {
        resolvedProjId = remoteToLocalProjIdMap.get(resolvedProjId);
      }

      if (!targetItem) {
        const newItem: CredentialItem = {
          ...rItem,
          projectId: resolvedProjId
        };
        finalItems.push(newItem);

        // Ensure project.credentialIds contains this new item's ID
        if (resolvedProjId) {
          const proj = finalProjects.find(p => p.id === resolvedProjId);
          if (proj && !proj.credentialIds.includes(newItem.id)) {
            proj.credentialIds.push(newItem.id);
          }
        }
      } else {
        // If local item exists but didn't have projectId, or if resolvedProjId exists
        if (!targetItem.projectId && resolvedProjId) {
          targetItem.projectId = resolvedProjId;
        }
        if (targetItem.projectId) {
          const proj = finalProjects.find(p => p.id === targetItem.projectId);
          if (proj && !proj.credentialIds.includes(targetItem.id)) {
            proj.credentialIds.push(targetItem.id);
          }
        }
      }
    }

    return { items: finalItems, projects: finalProjects };
  }
}
