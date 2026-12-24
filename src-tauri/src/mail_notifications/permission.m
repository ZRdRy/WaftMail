#import <Foundation/Foundation.h>
#import <UserNotifications/UserNotifications.h>

// The permission query and delivery must use the same notification center.
API_AVAILABLE(macos(10.14))
@interface WaftNotificationDelegate : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation WaftNotificationDelegate
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))complete {
    // Rust already verified that no Waft window is being used, including a minimized active app.
    if (@available(macOS 11.0, *)) {
        complete(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList | UNNotificationPresentationOptionSound);
    } else {
        complete(UNNotificationPresentationOptionAlert | UNNotificationPresentationOptionSound);
    }
}
@end

void waft_deliver_notification(const char *body, void (*complete)(const char *)) {
    if (@available(macOS 10.14, *)) {
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        static WaftNotificationDelegate *delegate;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            delegate = [WaftNotificationDelegate new];
            center.delegate = delegate;
        });
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = @"Waft";
        content.body = [NSString stringWithUTF8String:body];
        content.sound = UNNotificationSound.defaultSound;
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString
                                                                              content:content trigger:nil];
        [center addNotificationRequest:request withCompletionHandler:^(NSError *error) {
            complete(error.localizedDescription.UTF8String);
        }];
    } else {
        complete("UserNotifications requires macOS 10.14");
    }
}

// Values shared with the Rust callback in permission.rs.
typedef NS_ENUM(int, WaftPermission) {
    WaftUnknown, WaftNotDetermined, WaftDenied, WaftAllowed, WaftQuiet,
    WaftNoBanners, WaftNoSound
};
typedef void (*WaftPermissionCallback)(void *, WaftPermission);

void waft_notification_permission(int request, void *context, WaftPermissionCallback complete) {
    if (@available(macOS 10.14, *)) {
        // currentNotificationCenter requires a real application bundle.
        if (NSBundle.mainBundle.bundleIdentifier == nil) {
            complete(context, WaftUnknown);
            return;
        }
        UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
        void (^readSettings)(void) = ^{
            [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
                WaftPermission state = WaftUnknown;
                switch (settings.authorizationStatus) {
                    case UNAuthorizationStatusNotDetermined: state = WaftNotDetermined; break;
                    case UNAuthorizationStatusDenied: state = WaftDenied; break;
                    case UNAuthorizationStatusProvisional: state = WaftQuiet; break;
                    case UNAuthorizationStatusAuthorized: {
                        BOOL banners = settings.alertSetting == UNNotificationSettingEnabled
                            && settings.alertStyle != UNAlertStyleNone;
                        BOOL sound = settings.soundSetting == UNNotificationSettingEnabled;
                        state = banners ? (sound ? WaftAllowed : WaftNoSound)
                                        : (sound ? WaftNoBanners : WaftQuiet);
                        break;
                    }
                    default: break;
                }
                complete(context, state);
            }];
        };
        if (request) {
            // The badge is the unread count on the Dock icon (#136).
            [center requestAuthorizationWithOptions:(UNAuthorizationOptionAlert | UNAuthorizationOptionSound
                                                     | UNAuthorizationOptionBadge)
                                  completionHandler:^(BOOL granted __attribute__((unused)), NSError *error) {
                if (error) complete(context, WaftUnknown);
                else readSettings();
            }];
        } else {
            readSettings();
        }
    } else {
        complete(context, WaftUnknown);
    }
}
