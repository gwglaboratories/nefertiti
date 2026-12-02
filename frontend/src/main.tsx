import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import App from './App.tsx'

export const APP_VERSION = 'v2.4.0-mlkem-pqc (Build: 2026-09-27T08:25Z)';

console.log(
  `%c 🚀 NEFERTITI HIVE FRONTEND ${APP_VERSION} `,
  'background: #101827; color: #d4af37; font-weight: bold; font-size: 14px; padding: 4px 8px; border-radius: 4px; border: 1px solid #d4af37;'
);

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
