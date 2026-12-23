// React Native / Expo usage of @novastera-oss/rn-cadmustera.
// A complete app is in bindings/react-native/example.
import { Directory, File, Paths } from 'expo-file-system';
import { extractToDirectory } from '@novastera-oss/rn-cadmustera';

export async function processDocument(fileUri: string) {
  const dir = new Directory(Paths.cache, 'report');
  const { assets } = await extractToDirectory(fileUri, dir.uri, { maxPages: 100 });
  return {
    // Text with links to the images: chunk it, or hand it to a model as it is.
    markdown: await new File(dir, 'document.md').text(),
    // For <Image source={{ uri }} />
    images: assets.map((a) => new File(dir, a.storage_uri).uri),
  };
}
