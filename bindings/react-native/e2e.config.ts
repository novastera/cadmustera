import type { E2EConfig } from 'e2e';
import { mobile } from '@e2e-dev/mobile';

const bundleId = 'com.novastera.rncadmustera.example';

// Release builds of `example`, with their JavaScript inside: no dev server. See README.md.
export default {
  tests: 'e2e/**/*.e2e.ts',
  workers: 1,
  targets: [
    {
      name: 'ios',
      engine: mobile({ platform: 'ios', device: process.env.E2E_IOS_DEVICE || 'iPhone 18 Pro' }),
      app: {
        bundleId,
        appPath: 'example/ios/build/Build/Products/Release-iphonesimulator/CadmusteraExample.app',
      },
    },
    {
      name: 'android',
      engine: mobile({ platform: 'android', device: process.env.E2E_ANDROID_DEVICE || 'Pixel_10_Pro' }),
      app: { bundleId, appPath: 'example/android/app/build/outputs/apk/release/app-release.apk' },
    },
  ],
} satisfies E2EConfig;
