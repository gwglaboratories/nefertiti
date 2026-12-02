import { useEffect, useState } from 'react';

export interface VisualViewportState {
  width: number;
  height: number;
  offsetTop: number;
  isMobile: boolean;
  isCompactMobile: boolean;
  isKeyboardOpen: boolean;
}

function readViewportState(): VisualViewportState {
  if (typeof window === 'undefined') {
    return {
      width: 1280,
      height: 800,
      offsetTop: 0,
      isMobile: false,
      isCompactMobile: false,
      isKeyboardOpen: false,
    };
  }

  const vv = window.visualViewport;
  const width = Math.round(vv?.width ?? window.innerWidth);
  const height = Math.round(vv?.height ?? window.innerHeight);
  const offsetTop = Math.round(vv?.offsetTop ?? 0);
  const isMobile = width < 768;
  const isCompactMobile = width <= 420;

  const activeEl = document.activeElement;
  const isInputFocused =
    !!activeEl &&
    (activeEl.tagName === 'INPUT' ||
      activeEl.tagName === 'TEXTAREA' ||
      (activeEl as HTMLElement).isContentEditable);

  // Detect software keyboard either via visualViewport shrinkage vs layout viewport
  // or via compact viewport height while a text control has focus.
  const shrunkByKeyboard = vv ? window.innerHeight - vv.height > 120 : false;
  const compactFocusedViewport = isMobile && isInputFocused && height <= 520;

  return {
    width,
    height,
    offsetTop,
    isMobile,
    isCompactMobile,
    isKeyboardOpen: shrunkByKeyboard || compactFocusedViewport,
  };
}

/**
 * Tracks mobile viewport dimensions and software-keyboard shrinkage via window.visualViewport.
 * Keeps chat headers/composers pinned within the visible viewport on 360px/390px devices.
 */
export function useVisualViewport(): VisualViewportState {
  const [state, setState] = useState<VisualViewportState>(() => readViewportState());

  useEffect(() => {
    const update = () => {
      const next = readViewportState();
      setState((prev) =>
        prev.width === next.width &&
        prev.height === next.height &&
        prev.offsetTop === next.offsetTop &&
        prev.isMobile === next.isMobile &&
        prev.isCompactMobile === next.isCompactMobile &&
        prev.isKeyboardOpen === next.isKeyboardOpen
          ? prev
          : next
      );
    };

    update();
    window.addEventListener('resize', update);
    window.addEventListener('orientationchange', update);
    document.addEventListener('focusin', update);
    document.addEventListener('focusout', update);

    const vv = window.visualViewport;
    if (vv) {
      vv.addEventListener('resize', update);
      vv.addEventListener('scroll', update);
    }

    return () => {
      window.removeEventListener('resize', update);
      window.removeEventListener('orientationchange', update);
      document.removeEventListener('focusin', update);
      document.removeEventListener('focusout', update);
      if (vv) {
        vv.removeEventListener('resize', update);
        vv.removeEventListener('scroll', update);
      }
    };
  }, []);

  return state;
}
