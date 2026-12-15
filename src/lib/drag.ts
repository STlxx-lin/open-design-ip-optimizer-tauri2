/** 拖拽超过这个位移才算拖动，否则按点击处理。 */
export const DRAG_THRESHOLD = 3;

/** 越界阻尼：超出范围后位移按 resistance 衰减，松手回弹。 */
export function rubberBand(value: number, min: number, max: number, resistance = 0.35): number {
  if (value < min) return min - (min - value) * resistance;
  if (value > max) return max + (value - max) * resistance;
  return value;
}
