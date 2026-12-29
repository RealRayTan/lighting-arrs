import { Fragment, useMemo, type HTMLAttributes } from 'react';
import { Parser } from 'budoux-parser';
import { model as zhHansModel } from 'budoux-zh-hans';

const zhParser = new Parser(zhHansModel);
const segmentCache = new Map<string, string[]>();

export function segmentZhHeading(text: string): string[] {
  const cached = segmentCache.get(text);
  if (cached) return cached;
  const chunks = zhParser.parse(text);
  if (segmentCache.size >= 256) {
    const firstKey = segmentCache.keys().next().value;
    if (firstKey !== undefined) segmentCache.delete(firstKey);
  }
  segmentCache.set(text, chunks);
  return chunks;
}

export interface ZhHeadingProps extends Omit<HTMLAttributes<HTMLHeadingElement>, 'children'> {
  as?: 'h1' | 'h2' | 'h3';
  text: string;
}

export function ZhHeading({ as: Tag = 'h2', text, className = '', ...rest }: ZhHeadingProps) {
  const chunks = useMemo(() => segmentZhHeading(text), [text]);
  return (
    <Tag data-budoux="" className={`zh-heading ${className}`} {...rest}>
      {chunks.map((chunk, i) => (
        <Fragment key={i}>
          {i > 0 && <wbr />}
          {chunk}
        </Fragment>
      ))}
    </Tag>
  );
}
