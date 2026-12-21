import React from 'react';

interface Props {
  orientation: 'horizontal' | 'vertical';
  onResize: (deltaPx: number) => void;
  ariaLabel: string;
}

export const SplitPaneResizer: React.FC<Props> = ({ orientation, onResize, ariaLabel }) => {
  const handleMouseDown = (e: React.MouseEvent) => {
    e.preventDefault();
    let lastPos = orientation === 'vertical' ? e.clientX : e.clientY;
    const isRtl = document.documentElement.dir === 'rtl';

    const onMouseMove = (moveEvent: MouseEvent) => {
      const currentPos = orientation === 'vertical' ? moveEvent.clientX : moveEvent.clientY;
      let delta = currentPos - lastPos;
      if (orientation === 'vertical' && isRtl) {
        delta = -delta;
      }
      lastPos = currentPos;
      if (delta !== 0) onResize(delta);
    };

    const onMouseUp = () => {
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', onMouseUp);
      document.body.style.cursor = '';
    };

    document.body.style.cursor = orientation === 'vertical' ? 'col-resize' : 'row-resize';
    window.addEventListener('mousemove', onMouseMove);
    window.addEventListener('mouseup', onMouseUp);
  };

  return (
    <div
      role="separator"
      aria-orientation={orientation}
      aria-label={ariaLabel}
      tabIndex={0}
      onMouseDown={handleMouseDown}
      onKeyDown={(e) => {
        const step = 24;
        if (orientation === 'vertical') {
          const isRtl = document.documentElement.dir === 'rtl';
          if (e.key === 'ArrowRight') {
            e.preventDefault();
            onResize(isRtl ? -step : step);
          }
          if (e.key === 'ArrowLeft') {
            e.preventDefault();
            onResize(isRtl ? step : -step);
          }
        } else {
          if (e.key === 'ArrowDown') {
            e.preventDefault();
            onResize(step);
          }
          if (e.key === 'ArrowUp') {
            e.preventDefault();
            onResize(-step);
          }
        }
      }}
      className={
        orientation === 'vertical'
          ? 'w-1.5 cursor-col-resize bg-transparent hover:bg-brand-primary/50 active:bg-brand-primary transition-colors shrink-0'
          : 'h-1.5 cursor-row-resize bg-transparent hover:bg-brand-primary/50 active:bg-brand-primary transition-colors shrink-0'
      }
    />
  );
};
