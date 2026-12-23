module.exports = {
  dependency: {
    platforms: {
      android: {
        sourceDir: './android',
        packageImportPath: 'import com.novastera.rncadmustera.RnCadmusteraPackage;',
        packageInstance: 'new RnCadmusteraPackage()',
      },
      ios: {},
    },
  },
};
