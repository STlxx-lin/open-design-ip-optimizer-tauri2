import { useRef, useState } from 'react';
import type { PointerEvent } from 'react';
import { DRAG_THRESHOLD, rubberBand } from '../lib/drag';
import type { LineKey } from '../types';

const OPTIONS: { key: LineKey; label: string }[] = [
  { key: 'primary', label: '主线路' },
  { key: 'backup', label: '备线路' },
];

interface Props {
  value: LineKey;
  onChange(next: LineKey): void;
}

/** 主/备切换：点按直接切，按住滑块可拖拽，越界带阻尼，松手归位。 */
export function LineSegmented({ value, onChange }: Props) {
  const trackRef = useRef<HTMLDivElement>(null);
  const [offset, setOffset] = useState<number | null>(null);
  const dragging = useRef(false);
  const origin = useRef({ x: 0, pos: 0, width: 0, moved: false });

  const index = OPTIONS.findIndex((option) => option.key === value);
  const draggingNow = offset !== null;
  // 拖拽中让文字高亮跟着滑块走，松手后才提交切换。
  const visual =
    draggingNow && offset > origin.current.width / 2 ? 1 : index;

  const handlePointerDown = (event: PointerEvent<HTMLDivElement>) => {
    const track = trackRef.current;
    if (!track) return;
    const rect = track.getBoundingClientRect();
    const width = (rect.width - 6) / 2;
    const pressed = event.clientX - rect.left < rect.width / 2 ? 0 : 1;

    if (pressed !== index) {
      onChange(OPTIONS[pressed].key);
      return;
    }

    event.currentTarget.setPointerCapture(event.pointerId);
    dragging.current = true;
    origin.current = { x: event.clientX, pos: pressed * width, width, moved: false };
    setOffset(origin.current.pos);
  };

  const handlePointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!dragging.current) return;
    const delta = event.clientX - origin.current.x;
    if (Math.abs(delta) > DRAG_THRESHOLD) origin.current.moved = true;
    const { pos, width } = origin.current;
    setOffset(rubberBand(pos + delta, 0, width));
  };

  const handlePointerUp = () => {
    if (!dragging.current) return;
    dragging.current = false;
    const { width } = origin.current;
    const released = offset ?? 0;
    setOffset(null);
    const next = released > width / 2 ? 1 : 0;
    if (next !== index) onChange(OPTIONS[next].key);
  };

  const handlePointerCancel = () => {
    dragging.current = false;
    setOffset(null);
  };

  return (
    <div
      ref={trackRef}
      className={`seg${draggingNow ? ' seg--dragging' : ''}`}
      role="tablist"
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={handlePointerCancel}
    >
      <span
        className="seg__thumb"
        style={{
          transform: draggingNow
            ? `translateX(${offset}px)`
            : `translateX(${index * 100}%)`,
        }}
      />
      {OPTIONS.map((option, i) => (
        <button
          key={option.key}
          type="button"
          role="tab"
          aria-selected={option.key === value}
          className={`seg__item${i === visual ? ' seg__item--on' : ''}`}
          onClick={() => onChange(option.key)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
