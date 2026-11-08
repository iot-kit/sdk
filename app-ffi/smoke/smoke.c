#include "iot_app.h"

#include <stdio.h>

int main(void) {
    iot_app_error error = {0};
    iot_app *app = iot_app_new(
        "{\"app_id\":\"qt-smoke\",\"broker\":{"
        "\"host\":\"127.0.0.1\",\"port\":1883}}",
        &error);
    if (app == NULL) {
        fprintf(stderr, "iot_app_new failed: %.*s\n", (int)error.message.len,
                error.message.data == NULL ? "" :
                (const char *)error.message.data);
        iot_app_free_bytes(error.message);
        return 1;
    }
    iot_app_free(app);
    return 0;
}
