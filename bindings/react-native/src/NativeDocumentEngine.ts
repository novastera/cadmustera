import type { TurboModule } from 'react-native';
import { TurboModuleRegistry } from 'react-native';

export interface Spec extends TurboModule {
  /** cadmustera_extract_file_json */
  extractDocument(fileUri: string, optionsJson: string): Promise<string>;
  /** cadmustera_extract_to_dir_json */
  extractToDirectory(fileUri: string, outDir: string, optionsJson: string): Promise<string>;
}

export default TurboModuleRegistry.getEnforcing<Spec>('DocumentEngine');
