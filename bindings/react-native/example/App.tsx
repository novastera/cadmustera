import { useState } from 'react';
import { Image, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { Asset } from 'expo-asset';
import { Directory, File, Paths } from 'expo-file-system';
import { extractDocument, extractToDirectory } from '@novastera-oss/rn-cadmustera';

interface Result {
  title?: string;
  text: string;
  images: string[];
}

async function fixtureUri(module: number): Promise<string> {
  const { localUri } = await Asset.fromModule(module).downloadAsync();
  if (!localUri) throw new Error('fixture has no local file');
  return localUri;
}

/** Markdown and images in files; only a summary crosses the bridge. */
async function toDirectory(module: number): Promise<Result> {
  // A space and an emoji: paths have to survive the way to Rust and back.
  const out = new Directory(Paths.cache, 'report 📄');
  if (out.exists) out.delete();
  const { metadata, assets } = await extractToDirectory(await fixtureUri(module), out.uri);
  return {
    title: metadata.title,
    text: await new File(out, 'document.md').text(),
    images: assets.map((asset) => new File(out, asset.storage_uri).uri),
  };
}

/** The whole document as an object. */
async function toObject(module: number): Promise<Result> {
  const document = await extractDocument(await fixtureUri(module), {
    tempDir: new Directory(Paths.cache, 'images').uri,
  });
  return {
    title: document.metadata.title,
    text: JSON.stringify({ elements: document.elements, tables: document.tables }),
    images: document.assets.map((asset: { storage_uri: string }) => asset.storage_uri),
  };
}

// Android drops the extension of bundled files: their names have to differ without it.
export default function App() {
  const [status, setStatus] = useState('ready');
  const [result, setResult] = useState<Result>();
  const [imageStatus, setImageStatus] = useState('none');

  const run = (extract: () => Promise<Result>) => async () => {
    setStatus('running');
    setResult(undefined);
    setImageStatus('none');
    try {
      setResult(await extract());
      setStatus('done');
    } catch (error) {
      const { code, message } = error as { code?: string; message: string };
      setStatus(`error ${code}: ${message}`);
    }
  };

  return (
    <View style={styles.screen}>
      <Button id="extract-pdf" label="Extract PDF" onPress={run(() => toDirectory(require('../../../fixtures/images.pdf')))} />
      <Button id="extract-docx" label="Extract DOCX" onPress={run(() => toObject(require('../../../fixtures/edge.docx')))} />
      <Button id="extract-encrypted" label="Extract encrypted PDF" onPress={run(() => toDirectory(require('../../../fixtures/encrypted.pdf')))} />
      <Text testID="status">{status}</Text>
      {result && (
        <>
          <Text testID="title">{result.title ?? 'no title'}</Text>
          <Text testID="image-count">{`images: ${result.images.length}`}</Text>
          <Text testID="image-status">{`image ${imageStatus}`}</Text>
          <Image
            testID="image"
            accessible
            accessibilityLabel="First image"
            source={{ uri: result.images[0] }}
            style={styles.image}
            onLoad={() => setImageStatus('loaded')}
            onError={({ nativeEvent }) => setImageStatus(`failed: ${nativeEvent.error}`)}
          />
          <ScrollView>
            <Text testID="text">{result.text}</Text>
          </ScrollView>
        </>
      )}
    </View>
  );
}

function Button({ id, label, onPress }: { id: string; label: string; onPress: () => void }) {
  return (
    <Pressable testID={id} accessibilityRole="button" onPress={onPress} style={styles.button}>
      <Text style={styles.label}>{label}</Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, gap: 8, paddingTop: 72, paddingHorizontal: 16, backgroundColor: '#fff' },
  button: { padding: 12, borderRadius: 8, backgroundColor: '#1d4ed8' },
  label: { color: '#fff', textAlign: 'center' },
  image: { width: 96, height: 72 },
});
