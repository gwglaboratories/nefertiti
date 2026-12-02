import React, { useState, useEffect } from 'react';
import { motion, AnimatePresence } from 'framer-motion';
import { Folder, FolderCheck, ShieldCheck, ChevronDown, Check, Unlock } from 'lucide-react';
import { CredentialStorageService } from '../services/credentialStorage.service';
import { ProjectSessionService } from '../services/projectSession.service';
import { VaultwardenSyncService } from '../services/vaultwardenSync.service';
import type { Project, CredentialItem } from '../types/credential.types';
import { MasterPasswordModal } from './MasterPasswordModal';

interface SessionProjectSelectorProps {
  sessionId: string;
  compact?: boolean;
}

export const SessionProjectSelector: React.FC<SessionProjectSelectorProps> = ({ sessionId, compact = false }) => {
  const [isOpen, setIsOpen] = useState(false);
  const [cryptoKey, setCryptoKey] = useState<CryptoKey | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [items, setItems] = useState<CredentialItem[]>([]);
  const [activeProjectId, setActiveProjectId] = useState<string | null>(null);
  const [showUnlockModal, setShowUnlockModal] = useState(false);

  useEffect(() => {
    let isMounted = true;
    ProjectSessionService.fetchSessionProject(sessionId).then((res) => {
      if (isMounted && res.projectId) {
        setActiveProjectId(res.projectId);
      }
    });

    const activeKey = CredentialStorageService.getActiveKey();
    if (activeKey) {
      setCryptoKey(activeKey);
      loadVaultData(activeKey);
    }

    const unsubscribe = CredentialStorageService.subscribe((key) => {
      setCryptoKey(key);
      if (key) {
        loadVaultData(key);
      } else {
        setProjects([]);
        setItems([]);
      }
    });

    return () => {
      isMounted = false;
      unsubscribe();
    };
  }, [sessionId]);

  const loadVaultData = async (key: CryptoKey) => {
    try {
      let vault = await CredentialStorageService.loadVault(key);
      const remotePayload = await VaultwardenSyncService.pullVaultwardenToLocal();
      if (remotePayload) {
        vault = VaultwardenSyncService.mergeVaultPayloads(vault, remotePayload);
        await CredentialStorageService.saveVault(key, vault);
      }
      setItems(vault.items);
      setProjects(vault.projects);
    } catch (err) {
      console.error('Failed to load projects from vault:', err);
    }
  };

  const handleUnlockSubmit = async (password: string) => {
    const key = await CredentialStorageService.unlockVault(password);
    setCryptoKey(key);
    setShowUnlockModal(false);
    await loadVaultData(key);
  };

  const handleSelectProject = (projectId: string | null) => {
    const selectedProj = projects.find((p) => p.id === projectId);
    ProjectSessionService.setSessionProject(sessionId, projectId, selectedProj?.name);
    setActiveProjectId(projectId);
    setIsOpen(false);
  };

  const getProjectKeyCount = (proj: Project): number => {
    const linked = new Set(proj.credentialIds || []);
    items.forEach((item) => {
      if (item.projectId === proj.id) {
        linked.add(item.id);
      }
    });
    return linked.size;
  };

  const activeProject = projects.find((p) => p.id === activeProjectId);
  const activeCredentialCount = activeProject
    ? getProjectKeyCount(activeProject)
    : 0;

  return (
    <div className="relative" style={{ position: 'relative' }}>
      {/* Selector Badge / Button */}
      <button
        onClick={() => setIsOpen(!isOpen)}
        style={{
          padding: compact ? '0.4rem 0.55rem' : '0.4rem 0.75rem',
          borderRadius: '0.75rem',
          fontSize: compact ? '0.72rem' : '0.78rem',
          fontWeight: 600,
          backgroundColor: activeProject ? 'rgba(192, 253, 18, 0.15)' : 'rgba(255, 255, 255, 0.05)',
          border: activeProject ? '1px solid #c0fd12' : '1px solid rgba(192, 253, 18, 0.25)',
          color: activeProject ? '#c0fd12' : '#cbd5e1',
          cursor: 'pointer',
          display: 'flex',
          alignItems: 'center',
          gap: compact ? '0.35rem' : '0.5rem',
          maxWidth: compact ? '8.5rem' : 'none',
          minWidth: 0,
          transition: 'all 0.15s ease'
        }}
        title="Associate Project & Preapproved Credentials with Chat Session"
      >
        {activeProject ? (
          <>
            <FolderCheck size={14} style={{ color: '#c0fd12', flexShrink: 0 }} />
            <span style={{ maxWidth: compact ? '4.5rem' : '7.5rem', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{activeProject.name}</span>
            {!compact && (
              <span style={{ padding: '0.1rem 0.4rem', borderRadius: '9999px', backgroundColor: 'rgba(192, 253, 18, 0.25)', fontSize: '10px', color: '#c0fd12', fontWeight: 700 }}>
                {activeCredentialCount} keys
              </span>
            )}
          </>
        ) : (
          <>
            <Folder size={14} style={{ color: '#94a3b8', flexShrink: 0 }} />
            <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              {compact
                ? (projects.length > 0 ? `Vault (${projects.length})` : 'Project')
                : (projects.length > 0 ? `Link Project (${projects.length})` : 'Link Project Credentials')}
            </span>
          </>
        )}
        <ChevronDown size={13} style={{ color: '#94a3b8', flexShrink: 0 }} />
      </button>

      {/* Popover Dropdown */}
      <AnimatePresence>
        {isOpen && (
          <>
            <div
              className="fixed inset-0 z-10"
              onClick={() => setIsOpen(false)}
              style={{ position: 'fixed', top: 0, left: 0, right: 0, bottom: 0, zIndex: 10 }}
            ></div>

            <motion.div
              initial={{ opacity: 0, scale: 0.95, y: 8 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95, y: 8 }}
              style={{
                position: compact ? 'fixed' : 'absolute',
                right: compact ? '0.75rem' : 0,
                top: compact ? '3.75rem' : undefined,
                marginTop: compact ? 0 : '0.75rem',
                width: compact ? 'min(18rem, calc(100vw - 1.5rem))' : '18rem',
                maxWidth: 'calc(100vw - 1.5rem)',
                backgroundColor: 'rgba(18, 20, 29, 0.96)',
                backdropFilter: 'blur(16px)',
                borderRadius: '1.25rem',
                border: '1px solid rgba(192, 253, 18, 0.3)',
                padding: '0.85rem',
                zIndex: 50,
                boxShadow: '0 20px 30px rgba(0, 0, 0, 0.85), 0 0 25px rgba(192, 253, 18, 0.12)',
              }}
            >
              <div style={{ borderBottom: '1px solid rgba(255, 255, 255, 0.1)', paddingBottom: '0.5rem', marginBottom: '0.5rem', display: 'flex', alignItems: 'center', justifyContent: 'space-between' }}>
                <span style={{ fontSize: '0.78rem', color: '#c0fd12', fontWeight: 700, display: 'flex', alignItems: 'center', gap: '0.35rem' }}>
                  <ShieldCheck size={15} /> AI Preapproved Credentials
                </span>
                {!cryptoKey && (
                  <button
                    onClick={() => setShowUnlockModal(true)}
                    style={{ fontSize: '10px', color: '#c0fd12', border: 'none', background: 'transparent', cursor: 'pointer', display: 'flex', alignItems: 'center', gap: '0.2rem', fontWeight: 700 }}
                  >
                    <Unlock size={11} /> Unlock Vault
                  </button>
                )}
              </div>

              <div style={{ padding: '0.2rem 0.25rem 0.5rem', fontSize: '10px', color: '#94a3b8' }}>
                Select a project below to preapprove its credentials for this chat thread:
              </div>

              {/* No Project / Unlinked option */}
              <button
                onClick={() => handleSelectProject(null)}
                style={{
                  width: '100%',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  padding: '0.55rem 0.75rem',
                  borderRadius: '0.75rem',
                  fontSize: '0.8rem',
                  border: activeProjectId === null ? '1px solid rgba(192, 253, 18, 0.3)' : '1px solid transparent',
                  cursor: 'pointer',
                  backgroundColor: activeProjectId === null ? 'rgba(192, 253, 18, 0.12)' : 'transparent',
                  color: activeProjectId === null ? '#c0fd12' : '#e2e8f0',
                  marginBottom: '0.35rem',
                  fontWeight: activeProjectId === null ? 700 : 500,
                  transition: 'all 0.15s ease'
                }}
              >
                <span>No Project Linked (Default)</span>
                {activeProjectId === null && <Check size={14} style={{ color: '#c0fd12' }} />}
              </button>

              {/* Projects List */}
              {projects.length === 0 ? (
                <div style={{ padding: '0.75rem', textAlign: 'center', fontSize: '0.75rem', color: '#94a3b8', fontStyle: 'italic' }}>
                  {cryptoKey ? 'No projects created in vault yet.' : 'Unlock vault to view projects.'}
                </div>
              ) : (
                <div style={{ maxHeight: '12rem', overflowY: 'auto' }}>
                  {projects.map((proj) => {
                    const isSelected = activeProjectId === proj.id;
                    const keyCount = getProjectKeyCount(proj);
                    return (
                      <button
                        key={proj.id}
                        onClick={() => handleSelectProject(proj.id)}
                        style={{
                          width: '100%',
                          display: 'flex',
                          alignItems: 'center',
                          justifyContent: 'space-between',
                          padding: '0.55rem 0.75rem',
                          borderRadius: '0.75rem',
                          fontSize: '0.8rem',
                          border: isSelected ? '1px solid rgba(192, 253, 18, 0.3)' : '1px solid transparent',
                          cursor: 'pointer',
                          backgroundColor: isSelected ? 'rgba(192, 253, 18, 0.12)' : 'transparent',
                          color: isSelected ? '#c0fd12' : '#e2e8f0',
                          marginBottom: '0.25rem',
                          fontWeight: isSelected ? 700 : 500,
                          transition: 'all 0.15s ease'
                        }}
                      >
                        <div style={{ display: 'flex', alignItems: 'center', gap: '0.5rem', overflow: 'hidden' }}>
                          <span style={{ width: '0.65rem', height: '0.65rem', borderRadius: '50%', backgroundColor: proj.color || '#c0fd12', flexShrink: 0 }}></span>
                          <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{proj.name}</span>
                        </div>
                        <div style={{ display: 'flex', alignItems: 'center', gap: '0.35rem', flexShrink: 0 }}>
                          <span style={{ padding: '0.1rem 0.35rem', borderRadius: '0.25rem', backgroundColor: 'rgba(255, 255, 255, 0.08)', color: '#cbd5e1', fontSize: '10px' }}>
                            {keyCount} keys
                          </span>
                          {isSelected && <Check size={14} style={{ color: '#c0fd12' }} />}
                        </div>
                      </button>
                    );
                  })}
                </div>
              )}
            </motion.div>
          </>
        )}
      </AnimatePresence>

      {/* Unlock Vault Modal */}
      {showUnlockModal && (
        <MasterPasswordModal
          mode="unlock"
          isOpen={true}
          onClose={() => setShowUnlockModal(false)}
          onSubmit={handleUnlockSubmit}
        />
      )}
    </div>
  );
};
