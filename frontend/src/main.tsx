import React from 'react';
import ReactDOM from 'react-dom/client';
import '@fontsource/ibm-plex-sans-arabic/400.css';
import '@fontsource/ibm-plex-sans-arabic/500.css';
import '@fontsource/ibm-plex-sans-arabic/600.css';
import '@fontsource/ibm-plex-sans-arabic/700.css';
import '@fontsource/jetbrains-mono/400.css';
import '@fontsource/jetbrains-mono/500.css';
import '@fontsource/jetbrains-mono/600.css';
import App from './App';
import ErrorBoundary from './components/common/ErrorBoundary';
import './index.css';

// Global error banner helper for desktop environment without visible DevTools console
function showGlobalErrorToast(message: string) {
  const existing = document.getElementById('subnova-global-error-toast');
  if (existing) {
    existing.textContent = message;
    return;
  }
  const toast = document.createElement('div');
  toast.id = 'subnova-global-error-toast';
  toast.style.position = 'fixed';
  toast.style.bottom = '1rem';
  toast.style.right = '1rem';
  toast.style.zIndex = '99999';
  toast.style.maxWidth = '420px';
  toast.style.padding = '10px 14px';
  toast.style.backgroundColor = '#450a0a';
  toast.style.color = '#fecaca';
  toast.style.border = '1px solid #b91c1c';
  toast.style.borderRadius = '8px';
  toast.style.fontSize = '12px';
  toast.style.fontFamily = 'monospace';
  toast.style.boxShadow = '0 10px 25px rgba(0,0,0,0.5)';
  toast.style.display = 'flex';
  toast.style.alignItems = 'center';
  toast.style.justifyContent = 'space-between';
  toast.style.gap = '8px';

  const textSpan = document.createElement('span');
  textSpan.style.flex = '1';
  textSpan.textContent = message;
  toast.appendChild(textSpan);

  const closeBtn = document.createElement('button');
  closeBtn.textContent = '✕';
  closeBtn.style.background = 'none';
  closeBtn.style.border = 'none';
  closeBtn.style.color = '#fca5a5';
  closeBtn.style.cursor = 'pointer';
  closeBtn.style.fontSize = '14px';
  closeBtn.onclick = () => toast.remove();
  toast.appendChild(closeBtn);

  document.body.appendChild(toast);
  setTimeout(() => {
    if (toast.parentElement) toast.remove();
  }, 8000);
}

// Capture unhandled asynchronous promise rejections and errors
window.addEventListener('unhandledrejection', (event) => {
  const msg = event.reason?.message || String(event.reason || 'Unhandled Promise Rejection');
  console.error('Unhandled Promise Rejection:', event.reason);
  showGlobalErrorToast(`Background error: ${msg}`);
});

window.addEventListener('error', (event) => {
  const msg = event.error?.message || event.message || 'Global application error';
  console.error('Global Error Captured:', event.error || event.message);
  showGlobalErrorToast(`Runtime error: ${msg}`);
});

const rootElement = document.getElementById('root');

if (!rootElement) {
  console.error('Critical Error: Failed to locate #root DOM element for SubNova Studio.');
  const fallback = document.createElement('div');
  fallback.id = 'root';
  fallback.style.padding = '2rem';
  fallback.style.color = '#F3F4F6';
  fallback.style.background = '#0A0B0E';
  fallback.style.fontFamily = '"IBM Plex Sans Arabic", "Segoe UI", system-ui, sans-serif';
  fallback.innerHTML = `
    <h2>Failed to locate #root DOM element for SubNova Studio.</h2>
    <p style="color:#9CA3AF;margin-top:0.5rem;">The application DOM container was not found. Please reload or restart the application.</p>
    <button onclick="window.location.reload()" style="margin-top:1rem;padding:8px 16px;background:#38BDF8;color:#06131C;border:none;border-radius:6px;cursor:pointer;font-weight:600;">
      Reload Application
    </button>
  `;
  document.body.appendChild(fallback);
  throw new Error('Failed to locate #root DOM element');
}

ReactDOM.createRoot(rootElement).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>
);
