// Which app opens After Effects projects by default (Preferences > Startup &
// Repair > File Association). LaunchServices calls; safe off the main thread.
#import <AppKit/AppKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

static NSString *const BAEAfterEffects = @"com.adobe.AfterEffects.application";

// After Effects declares .aep by extension only, so this is the dynamic type
// both apps' declarations map to.
static UTType *BAEAepType(void) { return [UTType typeWithFilenameExtension:@"aep"]; }

// The default app for .aep files: its name in `name` (UTF-8, empty when there
// is none) and what it is.
void bae_aep_default(char *name, size_t capacity, bool *is_bae, bool *is_ae, bool *ae_installed,
                     bool *can_set_bae) {
    @autoreleasepool {
        NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
        UTType *type = BAEAepType();
        NSURL *app = type ? [workspace URLForApplicationToOpenContentType:type] : nil;
        NSString *me = NSBundle.mainBundle.bundleIdentifier;
        NSString *identifier = app ? [NSBundle bundleWithURL:app].bundleIdentifier : nil;
        *is_bae = me != nil && [identifier isEqualToString:me];
        *is_ae = [identifier isEqualToString:BAEAfterEffects];
        *ae_installed = [workspace URLForApplicationWithBundleIdentifier:BAEAfterEffects] != nil;
        // Only an app bundle can be the default (not a bare executable).
        *can_set_bae = type != nil && me != nil &&
                       [NSBundle.mainBundle.bundleURL.pathExtension isEqualToString:@"app"];
        NSString *display = app ? [NSFileManager.defaultManager displayNameAtPath:app.path] : @"";
        if ([display.pathExtension isEqualToString:@"app"]) display = display.stringByDeletingPathExtension;
        if (capacity > 0 && ![display getCString:name maxLength:capacity encoding:NSUTF8StringEncoding]) {
            name[0] = 0;
        }
    }
}

// Makes After Effects (`to_ae`) or this app the default for .aep files and
// waits for LaunchServices' answer. Never call it on the main thread.
bool bae_aep_set_default(bool to_ae) {
    @autoreleasepool {
        NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
        UTType *type = BAEAepType();
        NSURL *app = to_ae ? [workspace URLForApplicationWithBundleIdentifier:BAEAfterEffects]
                           : NSBundle.mainBundle.bundleURL;
        if (type == nil || app == nil) return false;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block bool ok = false;
        [workspace setDefaultApplicationAtURL:app
                            toOpenContentType:type
                            completionHandler:^(NSError *error) {
                              ok = error == nil;
                              dispatch_semaphore_signal(done);
                            }];
        // The system may ask the user first: give them time.
        dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_SEC));
        return ok;
    }
}
