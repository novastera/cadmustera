// React Native / Expo usage of @novastera-oss/rn-cadmustera.
import * as FileSystem from 'expo-file-system';
import { extractToDirectory } from '../../bindings/react-native/src';

export async function processDocument(fileUri: string) {
  const dir = FileSystem.cacheDirectory + 'report';
  const { assets } = await extractToDirectory(fileUri, dir, { maxPages: 100 });
  return {
    // Text with links to the images: chunk it, or hand it to a model as it is.
    markdown: await FileSystem.readAsStringAsync(`${dir}/document.md`),
    // For <Image source={{ uri }} />
    images: assets.map((a) => `${dir}/${a.storage_uri}`),
  };
}
