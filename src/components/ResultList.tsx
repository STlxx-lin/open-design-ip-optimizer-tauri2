import type { Candidate } from '../types';

interface Props {
  candidates: Candidate[];
  selectedIp: string | null;
  onSelect(ip: string): void;
}

/** 结果列表：只有发丝线分层的纯表格行，点按选中，按「应用」才生效。 */
export function ResultList({ candidates, selectedIp, onSelect }: Props) {
  return (
    <section className="results">
      <div className="results__head">
        <span className="results__title">结果</span>
      </div>

      <div className="cols" aria-hidden="true">
        <span>IP</span>
        <span>机房</span>
        <span className="num-r">p50</span>
        <span className="num-r">p95</span>
      </div>

      <div className="results__list">
        {candidates.map((candidate) => (
          <div
            key={candidate.id}
            role="button"
            tabIndex={0}
            className={`row${candidate.ip === selectedIp ? ' row--active' : ''}`}
            onClick={() => onSelect(candidate.ip)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault();
                onSelect(candidate.ip);
              }
            }}
          >
            <span className="row__ip num">{candidate.ip}</span>
            <span className="row__colo">{candidate.colo}</span>
            <span className="row__p50 num num-r">{candidate.p50}</span>
            <span className="row__p95 num num-r">{candidate.p95}</span>
          </div>
        ))}
      </div>
    </section>
  );
}
