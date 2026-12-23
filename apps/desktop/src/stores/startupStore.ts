import { create } from 'zustand';
import { isDemo } from '../ipc/demoMode';

/** False until the recorder engine has sent its state. */
export const useStartupStore = create<{ ready: boolean }>(() => ({ ready: isDemo() }));
