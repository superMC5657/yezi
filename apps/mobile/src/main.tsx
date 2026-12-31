import { createRoot } from 'react-dom/client';
import { App } from './App';
import './mobile.css';

const scheme = window.matchMedia('(prefers-color-scheme: dark)');
function applyTheme() {
  document.documentElement.dataset.theme = scheme.matches ? 'dark' : 'light';
}
applyTheme();
scheme.addEventListener('change', applyTheme);
createRoot(document.getElementById('root')!).render(<App />);
