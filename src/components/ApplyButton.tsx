interface Props {
  disabled: boolean;
  onClick(): void;
}

/** 把选中的结果落到当前线路。没有待应用的改动时禁用。 */
export function ApplyButton({ disabled, onClick }: Props) {
  return (
    <button type="button" className="apply" disabled={disabled} onClick={onClick}>
      应用
    </button>
  );
}
