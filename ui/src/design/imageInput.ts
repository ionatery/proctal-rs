import { addImage, IMAGE_TYPES, MAX_IMAGES } from '../ipc';

const isImage = (f: File) => IMAGE_TYPES.includes(f.type);

/** How many more images fit, given how many are attached. */
export const imageRoom = (attached: number) => Math.max(0, MAX_IMAGES - attached);
export const imageLimitMessage = `You can attach up to ${MAX_IMAGES} images. Remove one first.`;

async function send(files: File[], onError: (message: string) => void, room: () => number) {
  if (files.length > room()) {
    onError(imageLimitMessage);
    files = files.slice(0, room());
  }
  for (const f of files) {
    try {
      await addImage(new Uint8Array(await f.arrayBuffer()));
    } catch (e) {
      onError(e instanceof Error ? e.message : String(e));
    }
  }
}

const hasFiles = (e: DragEvent) => [...(e.dataTransfer?.types ?? [])].includes('Files');

/**
 * Image input for a window: paste (Ctrl/Cmd+V) and drag-drop. Files go to Rust as raw bytes
 * (PNG, JPEG or WebP); text pastes are left alone. `onDragging` drives the drop highlight.
 * Returns the cleanup function.
 */
export function listenForImages(
  onError: (message: string) => void,
  onDragging: (over: boolean) => void = () => {},
  room: () => number = () => MAX_IMAGES,
): () => void {
  let depth = 0;
  const onPaste = (e: ClipboardEvent) => {
    const files = [...(e.clipboardData?.files ?? [])];
    if (files.length === 0) return;
    const images = files.filter(isImage);
    e.preventDefault();
    if (images.length === 0) return onError('Use a PNG, JPEG or WebP image.');
    void send(images, onError, room);
  };
  const onDragEnter = (e: DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth++;
    onDragging(true);
  };
  const onDragOver = (e: DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault(); // Required, or the drop event never fires.
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
  };
  const onDragLeave = (e: DragEvent) => {
    if (!hasFiles(e)) return;
    depth = Math.max(0, depth - 1);
    if (depth === 0) onDragging(false);
  };
  const onDrop = (e: DragEvent) => {
    if (!hasFiles(e)) return;
    e.preventDefault();
    depth = 0;
    onDragging(false);
    const files = [...(e.dataTransfer?.files ?? [])];
    const images = files.filter(isImage);
    if (images.length === 0) return onError('Use a PNG, JPEG or WebP image.');
    void send(images, onError, room);
  };
  window.addEventListener('paste', onPaste);
  window.addEventListener('dragenter', onDragEnter);
  window.addEventListener('dragover', onDragOver);
  window.addEventListener('dragleave', onDragLeave);
  window.addEventListener('drop', onDrop);
  return () => {
    window.removeEventListener('paste', onPaste);
    window.removeEventListener('dragenter', onDragEnter);
    window.removeEventListener('dragover', onDragOver);
    window.removeEventListener('dragleave', onDragLeave);
    window.removeEventListener('drop', onDrop);
  };
}
