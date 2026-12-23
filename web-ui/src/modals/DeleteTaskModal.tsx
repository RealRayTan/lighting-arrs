import { Trash2 } from 'lucide-react';
import { GlassButton, GlassSlideToConfirm } from '@/components/liquid-glass';
import {
  GlassDialog,
  GlassDialogContent,
  GlassDialogDescription,
  GlassDialogIcon,
  GlassDialogTitle,
} from '@/components/liquid-glass/glass-dialog';
import { fmtBytes } from '@/lib/format';
import type { TorrentTask } from '@/lib/types';

export interface DeleteTaskModalProps {
  task: TorrentTask | null;
  onClose: () => void;
  onDelete: (hash: string, deleteFiles: boolean) => Promise<void>;
}

export function DeleteTaskModal({ task, onClose, onDelete }: DeleteTaskModalProps) {
  return (
    <GlassDialog open={task !== null} onOpenChange={(open) => !open && onClose()}>
      <GlassDialogContent
        dim={0.55}
        className="!w-[min(460px,calc(100vw-28px))] !rounded-[32px]"
      >
        <div className="space-y-4 overflow-visible">
          <div className="flex items-start gap-3.5">
            <GlassDialogIcon className="text-[#ff453a]">
              <Trash2 className="size-5" />
            </GlassDialogIcon>
            <div className="min-w-0 space-y-1">
              <GlassDialogTitle>移除下载任务</GlassDialogTitle>
              <GlassDialogDescription className="break-all">
                {task ? `${task.name}（${fmtBytes(task.sizeBytes)}）` : ''}
              </GlassDialogDescription>
            </div>
          </div>

          <div className="flex flex-col gap-3 overflow-visible pt-1">
            <GlassButton
              size="lg"
              material="tinted"
              className="w-full bg-neutral-900 text-white dark:bg-[#2a2d36] dark:text-white"
              onClick={async () => {
                if (!task) return;
                await onDelete(task.hash, false);
                onClose();
              }}
            >
              仅移除任务（保留硬盘文件）
            </GlassButton>

            <GlassSlideToConfirm
              mirror
              size="lg"
              hint
              pendingLabel="正在删除硬盘文件..."
              successLabel="已彻底删除 ✓"
              fillClassName="bg-[#ff3b30] text-white"
              className="w-full"
              onConfirm={async () => {
                if (!task) return;
                await onDelete(task.hash, true);
                onClose();
              }}
            >
              滑动确认 · 同时删除硬盘文件
            </GlassSlideToConfirm>

            <button
              type="button"
              onClick={onClose}
              className="h-9 w-full rounded-full text-xs font-medium opacity-65 transition-opacity hover:opacity-100"
            >
              取消
            </button>
          </div>
        </div>
      </GlassDialogContent>
    </GlassDialog>
  );
}
