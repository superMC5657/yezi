/** 精选与分类卡片网格的内容区断点（CSS px）：内容区不超过该宽度时切到 2 列 / 1 列。 */
export const TWO_COLUMN_MAX_WIDTH = 799;
export const ONE_COLUMN_MAX_WIDTH = 439;

/** 断点对应的内容区容器查询，与 CSS 中的写法逐字一致。 */
export const contentContainerQuery = (maxWidth: number) => `@container content (max-width: ${maxWidth}px)`;
