import type { ScanPhase } from '../hooks/useScan';
import type { ScanProgress } from '../types';

interface Props {
  phase: ScanPhase;
  progress: ScanProgress;
  onStart(): void;
  onCancel(): void;
}

/** 核心 CTA：默认「优选」，扫描中变为可中断的进度态。 */
export function OptimizeButton({ phase, progress, onStart, onCancel }: Props) {
  const scanning = phase === 'scanning';
  const ratio = progress.total > 0 ? progress.done / progress.total : 0;

  return (
    <button
      type="button"
      className="cta"
      onClick={scanning ? onCancel : onStart}
      aria-label={scanning ? '取消扫描' : '优选'}
    >
      <span className="cta__label">{scanning ? '取消' : '优选'}</span>
      {scanning && (
        <span className="cta__track">
          <span className="cta__bar" style={{ width: `${ratio * 100}%` }} />
        </span>
      )}
    </button>
  );
}
