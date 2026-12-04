import type { ProctalError } from '../bindings/ProctalError';

/** Copy rule (PLAN section 5): say what happened and how to fix it. `null` = not worth showing. */
export function describeError(e: ProctalError): string | null {
  switch (e.kind) {
    case 'Cancelled':
      return null;
    case 'NotConfigured':
      return 'No connection is set up yet. Open Connection in the main window and add your API key.';
    case 'PermissionDenied':
      return `Proctal needs ${e.detail === 'Microphone' ? 'microphone' : e.detail === 'SystemAudio' ? 'system audio' : 'screen recording'} access. Allow it in system settings, then try again.`;
    case 'SilentSystemAudio':
      return 'No sound is coming from system audio. Play something, or check the output device in Audio.';
    case 'InvalidEndpoint':
      return `The endpoint is not allowed (${e.detail}). Use an Azure OpenAI, Azure AI or api.openai.com address in Connection.`;
    case 'Capture':
      return `Could not capture the screen: ${e.detail}. Allow screen recording in system settings, or paste an image instead.`;
    case 'Network':
      return `Could not reach the provider (${e.detail}). Check your connection and try again.`;
    case 'Provider':
      return `The provider returned an error (${e.detail.status}): ${e.detail.message}. Check your model and endpoint in Connection.`;
    case 'Device':
      return `Audio device problem: ${e.detail}. Pick another device in Audio.`;
    case 'Storage':
      return `Could not save data: ${e.detail}. Check free disk space and permissions.`;
    case 'Import':
      return `Could not import the file: ${e.detail}. Try a PDF, DOCX or text file.`;
    case 'NothingToAnswer':
      return 'There is nothing to answer yet. Type a question, or listen until the interviewer asks one.';
    case 'NoAnswerCaptured':
      return 'No answer was captured. Check that the microphone is on, then answer again.';
    case 'Unsupported':
      return `Not supported here: ${e.detail}.`;
  }
}
