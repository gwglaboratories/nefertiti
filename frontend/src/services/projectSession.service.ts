import { MlkemService } from './mlkem.service';

const SESSION_PROJECT_PREFIX = 'hive_session_project_';

export class ProjectSessionService {
  /**
   * Get the Project ID linked to a specific chat session from local storage.
   */
  public static getSessionProject(sessionId: string): string | null {
    if (!sessionId) return null;
    return localStorage.getItem(SESSION_PROJECT_PREFIX + sessionId);
  }

  /**
   * Bind a chat session to a Project ID and Project Name (syncs to backend & localStorage).
   */
  public static async setSessionProject(
    sessionId: string,
    projectId: string | null,
    projectName?: string | null
  ): Promise<void> {
    if (!sessionId) return;

    if (!projectId) {
      localStorage.removeItem(SESSION_PROJECT_PREFIX + sessionId);
      localStorage.removeItem('hive_last_selected_project_id');
      localStorage.removeItem('hive_last_selected_project_name');
    } else {
      localStorage.setItem(SESSION_PROJECT_PREFIX + sessionId, projectId);
      localStorage.setItem('hive_last_selected_project_id', projectId);
      if (projectName) {
        localStorage.setItem('hive_last_selected_project_name', projectName);
      }
    }

    try {
      await MlkemService.sendEncryptedWsVaultSync({
        event: 'set_session_project',
        session_id: sessionId,
        project_id: projectId,
        project_name: projectName || null
      });
    } catch (err) {
      console.warn(`Failed to sync project binding for session ${sessionId} over ML-KEM:`, err);
    }
  }

  /**
   * Fetch project binding from backend for a specific session.
   */
  public static async fetchSessionProject(sessionId: string): Promise<{ projectId: string | null; projectName: string | null }> {
    if (!sessionId) return { projectId: null, projectName: null };
    try {
      const wsData = await MlkemService.sendEncryptedWsVaultSync({
        event: 'get_session_project',
        session_id: sessionId
      });

      if (wsData && wsData.data) {
        if (wsData.data.project_id) {
          localStorage.setItem(SESSION_PROJECT_PREFIX + sessionId, wsData.data.project_id);
          localStorage.setItem('hive_last_selected_project_id', wsData.data.project_id);
          if (wsData.data.project_name) {
            localStorage.setItem('hive_last_selected_project_name', wsData.data.project_name);
          }
          return { projectId: wsData.data.project_id, projectName: wsData.data.project_name };
        }
      }
    } catch (err) {
      console.warn(`Failed to fetch project for session ${sessionId} over ML-KEM:`, err);
    }

    const localProj = this.getSessionProject(sessionId);
    if (localProj) {
      const lastProjName = localStorage.getItem('hive_last_selected_project_name');
      return { projectId: localProj, projectName: lastProjName };
    }

    const lastProjectId = localStorage.getItem('hive_last_selected_project_id');
    const lastProjectName = localStorage.getItem('hive_last_selected_project_name');
    if (lastProjectId) {
      this.setSessionProject(sessionId, lastProjectId, lastProjectName);
      return { projectId: lastProjectId, projectName: lastProjectName };
    }

    return { projectId: null, projectName: null };
  }

  /**
   * Remove project binding for a session.
   */
  public static clearSessionProject(sessionId: string): void {
    if (!sessionId) return;
    localStorage.removeItem(SESSION_PROJECT_PREFIX + sessionId);
    this.setSessionProject(sessionId, null);
  }
}
