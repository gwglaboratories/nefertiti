import React from 'react';
import ReactDOM from 'react-dom/client';
import { App } from './App';
import './index.css';

// Polyfill Object.hasOwn for older macOS WKWebView (Safari < 15.4 / macOS Monterey 12.2 & earlier)
if (typeof (Object as unknown as { hasOwn?: unknown }).hasOwn !== 'function') {
  Object.defineProperty(Object, 'hasOwn', {
    value: (obj: object, prop: PropertyKey) =>
      Object.prototype.hasOwnProperty.call(obj, prop),
    configurable: true,
    writable: true,
  });
}

interface ErrorBoundaryState {
  error: Error | null;
}

class AppErrorBoundary extends React.Component<
  { children: React.ReactNode },
  ErrorBoundaryState
> {
  constructor(props: { children: React.ReactNode }) {
    super(props);
    this.state = { error: null };
  }

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div
          style={{
            minHeight: '100vh',
            background: '#08090d',
            color: '#f8fafc',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            padding: '2rem',
            fontFamily: 'Inter, system-ui, sans-serif',
          }}
        >
          <div
            style={{
              maxWidth: '520px',
              background: '#111521',
              border: '1px solid rgba(248,113,113,0.45)',
              borderRadius: '0.9rem',
              padding: '1.35rem',
            }}
          >
            <h2 style={{ margin: '0 0 0.5rem', fontSize: '1.1rem', color: '#fca5a5' }}>
              Something went wrong displaying this view
            </h2>
            <p style={{ margin: '0 0 1rem', fontSize: '0.84rem', color: '#cbd5e1', lineHeight: 1.5 }}>
              {this.state.error.message || 'An unexpected display error occurred.'}
            </p>
            <button
              className="btn btn-lime"
              onClick={() => {
                this.setState({ error: null });
                window.location.reload();
              }}
            >
              Reload App
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <AppErrorBoundary>
      <App />
    </AppErrorBoundary>
  </React.StrictMode>
);
