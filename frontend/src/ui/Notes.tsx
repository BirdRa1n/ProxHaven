import type { ReactNode } from 'react';

const INLINE = /\*\*([^*]+)\*\*|`([^`]+)`|\[([^\]]+)\]\(([^)\s]+)\)/g;

/** Negrito, código e links https. O resto aparece como texto, nunca como HTML. */
function inline(text: string): ReactNode[] {
  const out: ReactNode[] = [];
  let end = 0;
  for (const match of text.matchAll(INLINE)) {
    const [all, bold, code, label, url] = match;
    out.push(text.slice(end, match.index));
    end = match.index + all.length;
    if (bold) out.push(<strong key={end}>{bold}</strong>);
    else if (code) out.push(<code key={end}>{code}</code>);
    else if (url?.startsWith('https://')) out.push(<a key={end} href={url} target="_blank" rel="noreferrer">{label}</a>);
    else out.push(label);
  }
  return [...out, text.slice(end)];
}

type Block = { kind: 'title'; text: string } | { kind: 'text'; text: string } | { kind: 'list'; items: string[] };

function blocks(text: string): Block[] {
  const out: Block[] = [];
  let open = false;
  for (const line of text.split('\n')) {
    const last = out.at(-1);
    const title = /^#{1,6}\s+(.*)/.exec(line);
    const item = /^\s*[-*]\s+(.*)/.exec(line);
    if (!line.trim()) {
      open = false;
    } else if (title) {
      out.push({ kind: 'title', text: title[1]! });
      open = false;
    } else if (item) {
      if (last?.kind === 'list') last.items.push(item[1]!);
      else out.push({ kind: 'list', items: [item[1]!] });
      open = true;
    } else if (open && last?.kind === 'list') {
      last.items.push(`${last.items.pop()} ${line.trim()}`);
    } else if (open && last?.kind === 'text') {
      last.text += ` ${line.trim()}`;
    } else {
      out.push({ kind: 'text', text: line.trim() });
      open = true;
    }
  }
  return out;
}

/** Notas de uma versão: o pouco de Markdown que elas usam. São sempre em inglês. */
export function Notes({ text }: { text: string }) {
  return (
    <div className="notes" lang="en">
      {blocks(text).map((block, i) =>
        block.kind === 'list' ? (
          <ul key={i}>
            {block.items.map((item, j) => (
              <li key={j}>{inline(item)}</li>
            ))}
          </ul>
        ) : block.kind === 'title' ? (
          <h4 key={i}>{inline(block.text)}</h4>
        ) : (
          <p key={i}>{inline(block.text)}</p>
        ),
      )}
    </div>
  );
}
