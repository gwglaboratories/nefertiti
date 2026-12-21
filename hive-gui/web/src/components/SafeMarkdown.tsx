import React from 'react';
import { SecurityBridge } from '../services/tauri';

interface Props {
  content: string;
}

function handleLinkClick(e: React.MouseEvent<HTMLAnchorElement>, href: string) {
  e.preventDefault();
  SecurityBridge.openExternalUrl(href).catch(() => {});
}

/**
 * Safari 13+ / older macOS WKWebView-safe Markdown renderer.
 * Uses pure React elements (no dangerouslySetInnerHTML), zero regex lookbehinds,
 * and zero ES2022+ APIs so it never crashes on older macOS Monterey/Big Sur WebKit.
 */
export const SafeMarkdown: React.FC<Props> = ({ content }) => {
  const safeText = typeof content === 'string' ? content : String(content ?? '');
  const blocks = parseBlocks(safeText);
  return <div className="chat-markdown">{blocks}</div>;
};

function isSafeUrl(url: string): boolean {
  const lower = url.trim().toLowerCase();
  return (
    lower.startsWith('https://') ||
    lower.startsWith('http://') ||
    lower.startsWith('mailto:')
  );
}

function renderInline(text: string, keyPrefix: string): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  // Matches: inline code, markdown link, bold, strikethrough, italic, or bare https? URL
  // Strictly avoids regex lookbehinds (?<= / ?<!) for Safari < 16.4 compatibility.
  const tokenRe =
    /(`[^`\n]+`)|(\[([^\]\n]+)\]\(([^)\s]+)\))|(\*\*([^*\n]+)\*\*)|(~~([^~\n]+)~~)|(\*([^*\n]+)\*)|(https?:\/\/[^\s<>()]+[^\s<>().,;:!?"'])/g;

  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let partIdx = 0;

  while ((match = tokenRe.exec(text)) !== null) {
    if (match.index > lastIndex) {
      nodes.push(text.slice(lastIndex, match.index));
    }

    const key = `${keyPrefix}-${partIdx++}`;
    if (match[1]) {
      nodes.push(<code key={key}>{match[1].slice(1, -1)}</code>);
    } else if (match[2]) {
      const label = match[3];
      const href = match[4];
      if (isSafeUrl(href)) {
        nodes.push(
          <a
            key={key}
            href={href}
            target="_blank"
            rel="noopener noreferrer"
            onClick={(e) => handleLinkClick(e, href)}
          >
            {label}
          </a>
        );
      } else {
        nodes.push(label);
      }
    } else if (match[5]) {
      nodes.push(<strong key={key}>{renderInline(match[6], `${key}-b`)}</strong>);
    } else if (match[7]) {
      nodes.push(<del key={key}>{renderInline(match[8], `${key}-s`)}</del>);
    } else if (match[9]) {
      nodes.push(<em key={key}>{renderInline(match[10], `${key}-i`)}</em>);
    } else if (match[11]) {
      const href = match[11];
      nodes.push(
        <a
          key={key}
          href={href}
          target="_blank"
          rel="noopener noreferrer"
          onClick={(e) => handleLinkClick(e, href)}
        >
          {href}
        </a>
      );
    }

    lastIndex = match.index + match[0].length;
  }

  if (lastIndex < text.length) {
    nodes.push(text.slice(lastIndex));
  }

  return nodes;
}

function isTableSeparator(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed.includes('|') || !trimmed.includes('-')) return false;
  return /^\|?[\s:|\-]+\|?$/.test(trimmed);
}

function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith('|')) trimmed = trimmed.slice(1);
  if (trimmed.endsWith('|')) trimmed = trimmed.slice(0, -1);
  return trimmed.split('|').map((cell) => cell.trim());
}

function parseBlocks(text: string): React.ReactNode[] {
  const lines = text.replace(/\r\n/g, '\n').split('\n');
  const out: React.ReactNode[] = [];
  let i = 0;
  let blockIdx = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // Fenced code block
    if (trimmed.startsWith('```')) {
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith('```')) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      out.push(
        <pre key={`b-${blockIdx++}`}>
          <code>{codeLines.join('\n')}</code>
        </pre>
      );
      continue;
    }

    // Horizontal rule
    if (/^([-*_])\1\1+$/.test(trimmed)) {
      out.push(<hr key={`b-${blockIdx++}`} />);
      i += 1;
      continue;
    }

    // Headings (# to ####)
    const headingMatch = /^(#{1,4})\s+(.+)$/.exec(trimmed);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const content = renderInline(headingMatch[2], `h-${blockIdx}`);
      const key = `b-${blockIdx++}`;
      if (level === 1) out.push(<h1 key={key}>{content}</h1>);
      else if (level === 2) out.push(<h2 key={key}>{content}</h2>);
      else if (level === 3) out.push(<h3 key={key}>{content}</h3>);
      else out.push(<h4 key={key}>{content}</h4>);
      i += 1;
      continue;
    }

    // GFM Table
    if (trimmed.includes('|') && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const headerCells = splitTableRow(line);
      i += 2;
      const bodyRows: string[][] = [];
      while (i < lines.length && lines[i].trim().includes('|') && lines[i].trim() !== '') {
        bodyRows.push(splitTableRow(lines[i]));
        i += 1;
      }
      const bKey = `b-${blockIdx++}`;
      out.push(
        <table key={bKey}>
          <thead>
            <tr>
              {headerCells.map((cell, ci) => (
                <th key={`${bKey}-th-${ci}`}>{renderInline(cell, `${bKey}-th-${ci}`)}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {bodyRows.map((row, ri) => (
              <tr key={`${bKey}-tr-${ri}`}>
                {row.map((cell, ci) => (
                  <td key={`${bKey}-td-${ri}-${ci}`}>
                    {renderInline(cell, `${bKey}-td-${ri}-${ci}`)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      );
      continue;
    }

    // Blockquote
    if (trimmed.startsWith('>')) {
      const quoteLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        quoteLines.push(lines[i].trim().replace(/^>\s?/, ''));
        i += 1;
      }
      const bKey = `b-${blockIdx++}`;
      out.push(
        <blockquote key={bKey}>
          {renderInline(quoteLines.join(' '), `${bKey}-q`)}
        </blockquote>
      );
      continue;
    }

    // Unordered list
    if (/^[-*•]\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && /^[-*•]\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^[-*•]\s+/, ''));
        i += 1;
      }
      const bKey = `b-${blockIdx++}`;
      out.push(
        <ul key={bKey}>
          {items.map((item, idx) => (
            <li key={`${bKey}-li-${idx}`}>{renderInline(item, `${bKey}-li-${idx}`)}</li>
          ))}
        </ul>
      );
      continue;
    }

    // Ordered list
    if (/^\d+[.)]\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && /^\d+[.)]\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^\d+[.)]\s+/, ''));
        i += 1;
      }
      const bKey = `b-${blockIdx++}`;
      out.push(
        <ol key={bKey}>
          {items.map((item, idx) => (
            <li key={`${bKey}-oli-${idx}`}>{renderInline(item, `${bKey}-oli-${idx}`)}</li>
          ))}
        </ol>
      );
      continue;
    }

    // Paragraph (collect consecutive plain lines)
    const paraLines: string[] = [];
    while (i < lines.length) {
      const cur = lines[i].trim();
      if (
        !cur ||
        cur.startsWith('```') ||
        cur.startsWith('>') ||
        /^(#{1,4})\s+/.test(cur) ||
        /^[-*•]\s+/.test(cur) ||
        /^\d+[.)]\s+/.test(cur) ||
        /^([-*_])\1\1+$/.test(cur) ||
        (cur.includes('|') && i + 1 < lines.length && isTableSeparator(lines[i + 1]))
      ) {
        break;
      }
      paraLines.push(lines[i]);
      i += 1;
    }
    const bKey = `b-${blockIdx++}`;
    out.push(
      <p key={bKey}>
        {paraLines.map((pl, idx) => (
          <React.Fragment key={`${bKey}-p-${idx}`}>
            {idx > 0 && <br />}
            {renderInline(pl, `${bKey}-p-${idx}`)}
          </React.Fragment>
        ))}
      </p>
    );
  }

  return out;
}
