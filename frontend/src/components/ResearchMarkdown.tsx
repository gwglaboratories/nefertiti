import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { ArrowUpLeft, BookOpen, ChevronDown, ChevronUp, ExternalLink } from 'lucide-react';
import { sanitizeExternalUrl } from '../utils/security';

interface ExtractedReference {
  num: string;
  label: string;
  url?: string;
  anchorId: string;
}

interface ResearchMarkdownProps {
  content: string;
  scopeId: string;
}

/**
 * Extract numbered references (from a References/Sources section) and GFM footnote definitions
 * so inline `[1]` citations can link directly to them and mobile users get a compact citation jump bar.
 */
function extractReferencesAndLinkInlineCitations(
  markdown: string,
  scopePrefix: string
): { processedMarkdown: string; references: ExtractedReference[] } {
  const references: ExtractedReference[] = [];
  const refNums = new Set<string>();

  // 1. Parse GFM footnote definitions: [^1]: Text...
  const fnDefRe = /^\[\^([A-Za-z0-9_-]+)\]:\s*(.+)$/gm;
  let match: RegExpExecArray | null;
  while ((match = fnDefRe.exec(markdown)) !== null) {
    const id = match[1];
    const body = match[2].trim();
    const linkMatch = body.match(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/);
    const bareUrlMatch = body.match(/(https?:\/\/[^\s)]+)/);
    references.push({
      num: `^${id}`,
      label: (linkMatch ? linkMatch[1] : body).slice(0, 72),
      url: linkMatch ? linkMatch[2] : bareUrlMatch ? bareUrlMatch[1] : undefined,
      anchorId: `${scopePrefix}-user-content-fn-${id}`,
    });
  }

  // 2. Parse numbered items under a References / Sources / Citations heading
  const refSectionRe = /(?:^|\n)#{1,4}\s*(?:References|Sources|Citations|Bibliography)\s*\n([\s\S]*?)(?=\n#{1,4}\s|\n\[\^|\s*$)/i;
  const refSectionMatch = markdown.match(refSectionRe);
  if (refSectionMatch) {
    const sectionBody = refSectionMatch[1];
    const itemRe = /^\s*(?:(\d+)\.|\[(\d+)\])\s+(.+)$/gm;
    let itemMatch: RegExpExecArray | null;
    while ((itemMatch = itemRe.exec(sectionBody)) !== null) {
      const num = itemMatch[1] || itemMatch[2];
      const text = itemMatch[3].trim();
      refNums.add(num);
      const linkMatch = text.match(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/);
      const bareUrlMatch = text.match(/(https?:\/\/[^\s)]+)/);
      references.push({
        num,
        label: (linkMatch ? linkMatch[1] : text.replace(/\*\*/g, '')).slice(0, 72),
        url: linkMatch ? linkMatch[2] : bareUrlMatch ? bareUrlMatch[1] : undefined,
        anchorId: `${scopePrefix}-ref-${num}`,
      });
    }
  }

  if (refNums.size === 0) {
    return { processedMarkdown: markdown, references };
  }

  // Link standalone inline `[1]` / `[2]` outside fenced code blocks, inline code, and the References section itself
  const refSectionStart = refSectionMatch?.index ?? markdown.length;
  const head = markdown.slice(0, refSectionStart);
  const tail = markdown.slice(refSectionStart);

  // Split head by fenced code blocks and inline code so we never corrupt code snippets
  const segments = head.split(/(```[\s\S]*?```|`[^`\n]+`)/g);
  const linkedHead = segments
    .map((seg, i) => {
      if (i % 2 === 1) return seg; // code block or inline code
      return seg.replace(/(?<!\]|\[)\[(\d{1,3})\](?!\(|\[|:)/g, (full, num) => {
        if (!refNums.has(num)) return full;
        return `[[${num}]](#ref-${num})`;
      });
    })
    .join('');

  return {
    processedMarkdown: linkedHead + tail,
    references,
  };
}

function ScrollableTable({ children }: { children: React.ReactNode }) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const [hasOverflow, setHasOverflow] = useState(false);
  const [atRightEnd, setAtRightEnd] = useState(false);

  const checkOverflow = useCallback(() => {
    const el = containerRef.current;
    if (!el) return;
    const overflow = el.scrollWidth > el.clientWidth + 4;
    setHasOverflow(overflow);
    setAtRightEnd(el.scrollLeft + el.clientWidth >= el.scrollWidth - 4);
  }, []);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    checkOverflow();
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(checkOverflow);
      ro.observe(el);
    }
    window.addEventListener('resize', checkOverflow);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', checkOverflow);
    };
  }, [checkOverflow]);

  return (
    <div className="table-scroll-wrapper">
      {hasOverflow && (
        <div className="table-scroll-hint" aria-hidden="true">
          <span>{atRightEnd ? '← Swipe left for earlier columns' : 'Swipe horizontally to view all columns →'}</span>
        </div>
      )}
      <div
        ref={containerRef}
        className={`table-container${hasOverflow && !atRightEnd ? ' table-container-has-more' : ''}`}
        onScroll={checkOverflow}
        tabIndex={hasOverflow ? 0 : undefined}
        role="region"
        aria-label="Scrollable data table"
      >
        <table>{children}</table>
      </div>
    </div>
  );
}

export const ResearchMarkdown: React.FC<ResearchMarkdownProps> = ({ content, scopeId }) => {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const returnOriginRef = useRef<HTMLElement | null>(null);
  const [canReturnToCitation, setCanReturnToCitation] = useState(false);
  const [sourcesExpanded, setSourcesExpanded] = useState(false);

  const scopePrefix = useMemo(
    () => `msg-${scopeId.replace(/[^A-Za-z0-9_-]/g, '').slice(0, 24) || 's'}`,
    [scopeId]
  );

  const { processedMarkdown, references } = useMemo(
    () => extractReferencesAndLinkInlineCitations(content || '', scopePrefix),
    [content, scopePrefix]
  );

  // Attach deterministic scoped IDs to numbered Reference list items after render
  useEffect(() => {
    const root = containerRef.current;
    if (!root) return;
    const headings = Array.from(root.querySelectorAll('h1, h2, h3, h4'));
    for (const h of headings) {
      const title = (h.textContent || '').trim().toLowerCase();
      if (/^(references|sources|citations|bibliography)$/.test(title)) {
        let sib = h.nextElementSibling;
        while (sib && !/^H[1-4]$/.test(sib.tagName)) {
          if (sib.tagName === 'OL' || sib.tagName === 'UL') {
            const items = Array.from(sib.querySelectorAll(':scope > li'));
            items.forEach((li, idx) => {
              const num = String(idx + 1);
              li.setAttribute('id', `${scopePrefix}-ref-${num}`);
              li.setAttribute('data-citation-target', num);
            });
            break;
          }
          sib = sib.nextElementSibling;
        }
      }
    }
  }, [processedMarkdown, scopePrefix]);

  const highlightAndScrollToTarget = useCallback(
    (targetEl: HTMLElement | null, originEl?: HTMLElement | null) => {
      if (!targetEl) return false;
      if (originEl) {
        returnOriginRef.current = originEl;
        setCanReturnToCitation(true);
      }

      // Scroll smoothly within the nearest scrollable container (<main>)
      const scrollParent = targetEl.closest('main');
      if (scrollParent) {
        const parentRect = scrollParent.getBoundingClientRect();
        const targetRect = targetEl.getBoundingClientRect();
        const nextTop =
          scrollParent.scrollTop +
          (targetRect.top - parentRect.top) -
          Math.max(24, Math.floor(parentRect.height * 0.25));
        scrollParent.scrollTo({
          top: Math.max(0, nextTop),
          behavior: 'smooth',
        });
      } else {
        targetEl.scrollIntoView({ behavior: 'smooth', block: 'center' });
      }

      containerRef.current?.querySelectorAll('.citation-target-highlight').forEach((el) => {
        el.classList.remove('citation-target-highlight');
      });
      // Force reflow so repeat clicks re-trigger highlight animation
      void targetEl.offsetWidth;
      targetEl.classList.add('citation-target-highlight');
      window.setTimeout(() => {
        targetEl.classList.remove('citation-target-highlight');
      }, 2200);
      return true;
    },
    []
  );

  const resolveScopedTarget = useCallback(
    (rawHash: string): HTMLElement | null => {
      const root = containerRef.current;
      if (!root || !rawHash.startsWith('#')) return null;
      const frag = rawHash.slice(1);
      if (!frag) return null;

      const candidates = [
        frag,
        `${scopePrefix}-${frag}`,
        frag.startsWith('user-content-') ? `${scopePrefix}-${frag}` : `${scopePrefix}-user-content-${frag}`,
        frag.startsWith(`${scopePrefix}-`) ? frag.slice(scopePrefix.length + 1) : frag,
      ];

      for (const id of candidates) {
        const safeSelector = `[id="${id.replace(/"/g, '\\"')}"]`;
        const localHit = root.querySelector(safeSelector) as HTMLElement | null;
        if (localHit) return localHit;
      }
      return document.getElementById(frag);
    },
    [scopePrefix]
  );

  const handleReturnToCitation = () => {
    const origin = returnOriginRef.current;
    if (origin && document.contains(origin)) {
      highlightAndScrollToTarget(origin);
    }
    setCanReturnToCitation(false);
  };

  const scopeElementId = (id?: string) => {
    if (!id) return undefined;
    if (id.startsWith(`${scopePrefix}-`)) return id;
    return `${scopePrefix}-${id}`;
  };

  return (
    <div ref={containerRef} className="research-markdown-root">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          a: ({ node: _node, href, id, onClick, children, ...props }) => {
            const safeHref = sanitizeExternalUrl(href, true);
            const isInternalAnchor = safeHref.startsWith('#') && safeHref.length > 1;

            if (isInternalAnchor) {
              const rawFrag = safeHref.slice(1);
              const scopedHref = rawFrag.startsWith(`${scopePrefix}-`)
                ? `#${rawFrag}`
                : `#${scopePrefix}-${rawFrag}`;
              const isBackref =
                (props as Record<string, unknown>)['data-footnote-backref'] !== undefined ||
                rawFrag.includes('fnref');

              return (
                <a
                  {...props}
                  id={scopeElementId(id)}
                  href={scopedHref}
                  data-citation-ref={!isBackref ? rawFrag : undefined}
                  className={isBackref ? 'citation-backref' : 'citation-chip'}
                  onClick={(e) => {
                    e.preventDefault();
                    onClick?.(e);
                    const target = resolveScopedTarget(scopedHref);
                    highlightAndScrollToTarget(target, isBackref ? null : e.currentTarget);
                    if (isBackref) setCanReturnToCitation(false);
                  }}
                >
                  {children}
                </a>
              );
            }

            return (
              <a
                {...props}
                id={scopeElementId(id)}
                href={safeHref}
                target="_blank"
                rel="noopener noreferrer"
              >
                {children}
              </a>
            );
          },
          li: ({ node: _node, id, ...props }) => (
            <li {...props} id={scopeElementId(id)} />
          ),
          section: ({ node: _node, id, ...props }) => (
            <section {...props} id={scopeElementId(id)} />
          ),
          h2: ({ node: _node, id, ...props }) => (
            <h2 {...props} id={scopeElementId(id)} />
          ),
          table: ({ node: _node, children }) => <ScrollableTable>{children}</ScrollableTable>,
        }}
      >
        {processedMarkdown}
      </ReactMarkdown>

      {canReturnToCitation && (
        <div className="citation-return-bar">
          <button
            type="button"
            onClick={handleReturnToCitation}
            className="citation-return-btn"
          >
            <ArrowUpLeft size={14} />
            <span>Back to citation in text</span>
          </button>
        </div>
      )}

      {references.length > 0 && (
        <div className="citations-nav-box">
          <button
            type="button"
            className="citations-nav-toggle"
            onClick={() => setSourcesExpanded((prev) => !prev)}
            aria-expanded={sourcesExpanded}
          >
            <span style={{ display: 'inline-flex', alignItems: 'center', gap: '0.4rem' }}>
              <BookOpen size={13} style={{ color: '#c0fd12' }} />
              <span>Citations &amp; Sources ({references.length})</span>
            </span>
            {sourcesExpanded ? <ChevronUp size={14} /> : <ChevronDown size={14} />}
          </button>

          {sourcesExpanded && (
            <div className="citations-nav-list">
              {references.map((ref) => (
                <div key={ref.anchorId} className="citations-nav-item">
                  <button
                    type="button"
                    className="citations-nav-jump"
                    onClick={() => {
                      const target = resolveScopedTarget(`#${ref.anchorId}`);
                      highlightAndScrollToTarget(target);
                    }}
                  >
                    <span className="citations-nav-badge">[{ref.num.replace(/^\^/, '')}]</span>
                    <span className="citations-nav-label">{ref.label}</span>
                  </button>
                  {ref.url && (
                    <a
                      href={sanitizeExternalUrl(ref.url, false)}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="citations-nav-ext"
                      title="Open external source"
                      aria-label={`Open source ${ref.num}`}
                    >
                      <ExternalLink size={13} />
                    </a>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
