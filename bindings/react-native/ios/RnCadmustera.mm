#import "RnCadmustera.h"
#import "cadmustera.h"

// The return codes of cadmustera.h
static NSString *ErrorCode(int32_t code) {
  switch (code) {
    case 1:
      return @"invalid_argument";
    case 2:
      return @"invalid_options";
    case 4:
      return @"serialization_failed";
    default:
      return @"extraction_failed";
  }
}

// Copies a string of the library, and frees it.
static NSString *TakeString(char *string) {
  if (string == nullptr) {
    return nil;
  }
  NSString *copy = [NSString stringWithUTF8String:string];
  cadmustera_free_string(string);
  return copy;
}

static void Settle(int32_t code, char *json, char *error, RCTPromiseResolveBlock resolve, RCTPromiseRejectBlock reject) {
  NSString *result = TakeString(json);
  NSString *message = TakeString(error);
  if (code == 0 && result != nil) {
    resolve(result);
  } else {
    reject(ErrorCode(code), message ?: @"unknown error", nil);
  }
}

@implementation RnCadmustera {
  // Serial: documents wait for each other instead of adding up their memory.
  dispatch_queue_t _queue;
}

RCT_EXPORT_MODULE()

+ (BOOL)requiresMainQueueSetup {
  return NO;
}

- (instancetype)init {
  if (self = [super init]) {
    _queue = dispatch_queue_create("com.novastera.rncadmustera", DISPATCH_QUEUE_SERIAL);
  }
  return self;
}

- (void)extractDocument:(NSString *)fileUri
            optionsJson:(NSString *)optionsJson
                resolve:(RCTPromiseResolveBlock)resolve
                 reject:(RCTPromiseRejectBlock)reject {
  dispatch_async(_queue, ^{
    char *json = nullptr;
    char *error = nullptr;
    int32_t code = cadmustera_extract_file_json(fileUri.UTF8String, optionsJson.UTF8String, &json, &error);
    Settle(code, json, error, resolve, reject);
  });
}

- (void)extractToDirectory:(NSString *)fileUri
                    outDir:(NSString *)outDir
               optionsJson:(NSString *)optionsJson
                   resolve:(RCTPromiseResolveBlock)resolve
                    reject:(RCTPromiseRejectBlock)reject {
  dispatch_async(_queue, ^{
    char *json = nullptr;
    char *error = nullptr;
    int32_t code = cadmustera_extract_to_dir_json(
        fileUri.UTF8String, outDir.UTF8String, optionsJson.UTF8String, &json, &error);
    Settle(code, json, error, resolve, reject);
  });
}

- (std::shared_ptr<facebook::react::TurboModule>)getTurboModule:
    (const facebook::react::ObjCTurboModule::InitParams &)params {
  return std::make_shared<facebook::react::NativeRnCadmusteraSpecJSI>(params);
}

@end
