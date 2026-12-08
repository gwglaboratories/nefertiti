import React, { useState, useEffect } from 'react';
import { motion } from 'framer-motion';
import { FolderPlus, X, Save, Check, Key, Globe } from 'lucide-react';
import type { Project, CredentialItem } from '../types/credential.types';

interface ProjectModalProps {
  isOpen: boolean;
  onClose: () => void;
  onSave: (projectData: Partial<Project>) => void;
  initialProject?: Project | null;
  availableCredentials: CredentialItem[];
}

export const ProjectModal: React.FC<ProjectModalProps> = ({
  isOpen,
  onClose,
  onSave,
  initialProject,
  availableCredentials,
}) => {
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [selectedCredentialIds, setSelectedCredentialIds] = useState<string[]>([]);
  const [color, setColor] = useState('#d4af37'); // Default Nefertiti Gold

  const colorOptions = [
    { label: 'Gold', hex: '#d4af37' },
    { label: 'Blue', hex: '#3b82f6' },
    { label: 'Purple', hex: '#8b5cf6' },
    { label: 'Emerald', hex: '#10b981' },
    { label: 'Amber', hex: '#f59e0b' },
    { label: 'Rose', hex: '#f43f5e' },
  ];

  useEffect(() => {
    if (initialProject) {
      setName(initialProject.name || '');
      setDescription(initialProject.description || '');
      const linked = new Set(initialProject.credentialIds || []);
      if (availableCredentials) {
        availableCredentials.forEach((item) => {
          if (item.projectId === initialProject.id) {
            linked.add(item.id);
          }
        });
      }
      setSelectedCredentialIds(Array.from(linked));
      setColor(initialProject.color || '#d4af37');
    } else {
      setName('');
      setDescription('');
      setSelectedCredentialIds([]);
      setColor('#d4af37');
    }
  }, [initialProject, availableCredentials, isOpen]);

  if (!isOpen) return null;

  const toggleCredentialSelection = (id: string) => {
    setSelectedCredentialIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id]
    );
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;

    onSave({
      id: initialProject?.id,
      name: name.trim(),
      description: description.trim(),
      credentialIds: selectedCredentialIds,
      color,
    });

    onClose();
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/60 backdrop-blur-md" style={{ position: 'fixed', top: 0, left: 0, right: 0, bottom: 0, zIndex: 50, display: 'flex', alignItems: 'center', justifyContent: 'center', backgroundColor: 'rgba(0, 0, 0, 0.6)', backdropFilter: 'blur(8px)' }}>
      <motion.div
        initial={{ opacity: 0, scale: 0.95, y: 15 }}
        animate={{ opacity: 1, scale: 1, y: 0 }}
        exit={{ opacity: 0, scale: 0.95, y: 15 }}
        className="w-full max-w-lg bg-white border border-gold/30 rounded-3xl p-6 shadow-2xl relative overflow-hidden"
        style={{
          width: '100%',
          maxWidth: '32rem',
          backgroundColor: '#ffffff',
          border: '1px solid rgba(212, 175, 55, 0.3)',
          borderRadius: '1.5rem',
          padding: '1.75rem',
          boxShadow: '0 25px 50px -12px rgba(0, 0, 0, 0.25)',
          maxHeight: '90vh',
          overflowY: 'auto',
        }}
      >
        <div className="flex items-center justify-between mb-5 border-b border-gold/15 pb-3" style={{ borderBottom: '1px solid rgba(212,175,55,0.15)', paddingBottom: '0.75rem' }}>
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-2xl bg-gold-muted text-gold-dark flex items-center justify-center" style={{ width: '2.5rem', height: '2.5rem', borderRadius: '0.75rem', backgroundColor: 'var(--gold-muted)', color: 'var(--gold-dark)', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
              <FolderPlus size={20} />
            </div>
            <h3 className="text-xl font-bold text-slate-800 m-0" style={{ margin: 0, fontSize: '1.25rem', fontFamily: 'var(--serif)', color: 'var(--gold-dark)' }}>
              {initialProject ? 'Edit Project' : 'Create New Project'}
            </h3>
          </div>
          <button
            onClick={onClose}
            className="p-2 rounded-xl text-slate-400 hover:text-slate-600 hover:bg-slate-100 border-none bg-transparent cursor-pointer"
            style={{ border: 'none', background: 'transparent', color: '#94a3b8', cursor: 'pointer', padding: '0.5rem', borderRadius: '0.5rem' }}
          >
            <X size={20} />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4">
          <div>
            <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
              Project Name *
            </label>
            <input
              type="text"
              required
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="e.g. AI Audio Pipeline, E-Commerce Refactor"
              className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm"
              style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', boxSizing: 'border-box' }}
            />
          </div>

          <div>
            <label className="block text-xs font-semibold text-slate-600 mb-1" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.25rem', display: 'block' }}>
              Description
            </label>
            <textarea
              rows={2}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="Brief description of project scope and credentials..."
              className="w-full px-3 py-2 rounded-xl border border-slate-200 focus:outline-none focus:border-gold text-sm"
              style={{ width: '100%', padding: '0.55rem 0.75rem', borderRadius: '0.75rem', border: '1px solid #cbd5e1', fontSize: '0.875rem', outline: 'none', resize: 'vertical', boxSizing: 'border-box' }}
            />
          </div>

          <div>
            <label className="block text-xs font-semibold text-slate-600 mb-2" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.5rem', display: 'block' }}>
              Color Tag
            </label>
            <div className="flex items-center gap-3" style={{ display: 'flex', alignItems: 'center', gap: '0.75rem' }}>
              {colorOptions.map((opt) => (
                <button
                  type="button"
                  key={opt.hex}
                  onClick={() => setColor(opt.hex)}
                  className="w-7 h-7 rounded-full flex items-center justify-center border-2 transition-transform cursor-pointer"
                  style={{
                    width: '1.75rem',
                    height: '1.75rem',
                    borderRadius: '50%',
                    backgroundColor: opt.hex,
                    border: color === opt.hex ? '2px solid #0f172a' : '2px solid transparent',
                    cursor: 'pointer',
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'center',
                    boxShadow: color === opt.hex ? '0 0 0 2px rgba(212,175,55,0.4)' : 'none',
                  }}
                  title={opt.label}
                >
                  {color === opt.hex && <Check size={12} className="text-white" style={{ color: '#ffffff' }} />}
                </button>
              ))}
            </div>
          </div>

          <div>
            <label className="block text-xs font-semibold text-slate-600 mb-2" style={{ fontSize: '0.8rem', fontWeight: 600, color: '#475569', marginBottom: '0.5rem', display: 'block' }}>
              Assign Credentials to Project ({selectedCredentialIds.length} selected)
            </label>
            
            {availableCredentials.length === 0 ? (
              <div className="p-3 rounded-xl bg-slate-50 border border-slate-200 text-xs text-slate-500 text-center" style={{ padding: '0.75rem', borderRadius: '0.75rem', backgroundColor: '#f8fafc', border: '1px solid #e2e8f0', fontSize: '0.8rem', color: '#64748b', textAlign: 'center' }}>
                No credentials found in vault. Add credentials to vault first.
              </div>
            ) : (
              <div className="max-h-48 overflow-y-auto space-y-1.5 p-2 rounded-xl border border-slate-200 bg-slate-50/50" style={{ maxHeight: '12rem', overflowY: 'auto', padding: '0.5rem', borderRadius: '0.75rem', border: '1px solid #e2e8f0', backgroundColor: 'rgba(248, 250, 252, 0.6)' }}>
                {availableCredentials.map((item) => {
                  const isChecked = selectedCredentialIds.includes(item.id);
                  return (
                    <div
                      key={item.id}
                      onClick={() => toggleCredentialSelection(item.id)}
                      className={`flex items-center justify-between p-2.5 rounded-lg text-xs cursor-pointer transition-colors ${
                        isChecked ? 'bg-white border border-gold/40 shadow-sm' : 'hover:bg-slate-100 border border-transparent'
                      }`}
                      style={{
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                        padding: '0.6rem 0.75rem',
                        borderRadius: '0.5rem',
                        fontSize: '0.8rem',
                        cursor: 'pointer',
                        backgroundColor: isChecked ? '#ffffff' : 'transparent',
                        border: isChecked ? '1px solid rgba(212,175,55,0.4)' : '1px solid transparent',
                        boxShadow: isChecked ? '0 1px 2px rgba(0,0,0,0.05)' : 'none',
                      }}
                    >
                      <div className="flex items-center gap-2 truncate">
                        {item.type === 'site' ? <Globe size={14} className="text-slate-400" /> : <Key size={14} className="text-slate-400" />}
                        <span className="font-semibold text-slate-800 truncate" style={{ color: '#1e293b', fontWeight: 600 }}>{item.title}</span>
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500" style={{ fontSize: '10px', padding: '0.1rem 0.4rem', borderRadius: '0.25rem', backgroundColor: '#f1f5f9', color: '#64748b' }}>{item.category}</span>
                      </div>
                      <div className={`w-4 h-4 rounded flex items-center justify-center border ${isChecked ? 'bg-gold-dark border-gold-dark text-white' : 'border-slate-300'}`} style={{ width: '1rem', height: '1rem', borderRadius: '0.25rem', display: 'flex', alignItems: 'center', justifyContent: 'center', border: isChecked ? '1px solid var(--gold-dark)' : '1px solid #cbd5e1', backgroundColor: isChecked ? 'var(--gold-dark)' : 'transparent', color: '#ffffff' }}>
                        {isChecked && <Check size={10} />}
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          <div className="pt-3 flex items-center justify-end gap-3" style={{ paddingTop: '0.75rem', display: 'flex', justifyContent: 'flex-end', gap: '0.75rem' }}>
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-xl text-sm font-medium text-slate-600 hover:bg-slate-100 border-none bg-transparent cursor-pointer"
              style={{ padding: '0.5rem 1rem', borderRadius: '0.75rem', fontSize: '0.875rem', color: '#475569', border: 'none', background: 'transparent', cursor: 'pointer' }}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="px-5 py-2.5 rounded-xl text-sm font-semibold bg-gradient-to-r from-gold to-gold-dark text-white shadow-md hover:shadow-lg transition-all border-none cursor-pointer flex items-center gap-2"
              style={{
                padding: '0.65rem 1.25rem',
                borderRadius: '0.75rem',
                fontSize: '0.875rem',
                fontWeight: 600,
                background: 'linear-gradient(135deg, #d4af37 0%, #996515 100%)',
                color: '#ffffff',
                border: 'none',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                gap: '0.5rem',
              }}
            >
              <Save size={16} /> Save Project
            </button>
          </div>
        </form>
      </motion.div>
    </div>
  );
};
