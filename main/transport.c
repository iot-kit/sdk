#include "transport.h"

#include <ctype.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "cJSON.h"
#include "esp_event.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_timer.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/event_groups.h"
#include "freertos/queue.h"
#include "freertos/semphr.h"
#include "mqtt_client.h"
#include "nvs_flash.h"
#include "sdkconfig.h"

#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
#include "iot_device.h"
#endif

static const char *TAG = "transport";

#define RX_QUEUE_DEPTH 8
#define MQTT_WORK_BUFFER_BYTES 2048
#define WIFI_RETRY_INITIAL_MS 2000U
#define WIFI_RETRY_MAX_MS 30000U
#define WIFI_CONNECT_TIMEOUT_MS 15000U
#define WIFI_TASK_STACK_BYTES 4096
#define TRANSPORT_MAX_ID_LEN 128

#define WIFI_GOT_IP_BIT BIT0
#define WIFI_DISCONNECTED_BIT BIT1

typedef struct {
    uint8_t *data;
    size_t length;
} rx_frame_t;

typedef struct {
    uint8_t *data;
    size_t expected;
    size_t received;
    int msg_id;
} rx_assembly_t;

static transport_status_t s_status;
static SemaphoreHandle_t s_status_lock;
static SemaphoreHandle_t s_ffi_lock;
static EventGroupHandle_t s_network_events;
static QueueHandle_t s_rx_queue;
static esp_netif_t *s_station_netif;
static esp_event_handler_instance_t s_wifi_handler;
static esp_event_handler_instance_t s_ip_handler;
static esp_mqtt_client_handle_t s_mqtt;
static TaskHandle_t s_network_task;
#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
static iot_device *s_device;
#endif
static rx_assembly_t s_rx_assembly;
static char s_down_topic[TRANSPORT_MAX_ID_LEN + 16];
static char s_up_topic[TRANSPORT_MAX_ID_LEN + 14];
static char s_principal[TRANSPORT_MAX_ID_LEN + 8];
static char s_client_id[TRANSPORT_MAX_ID_LEN + 8];
static bool s_mqtt_configured;
static bool s_transport_initialized;

#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
static void status_format(char *destination, size_t capacity,
                          const char *format, ...)
{
    if (destination == NULL || capacity == 0 || format == NULL) {
        return;
    }

    va_list args;
    va_start(args, format);
    vsnprintf(destination, capacity, format, args);
    va_end(args);
}
#endif

static void set_status_message(char *destination, size_t capacity,
                               const char *message)
{
    if (destination == NULL || capacity == 0) {
        return;
    }
    snprintf(destination, capacity, "%s", message != NULL ? message : "");
}

static void set_error(const char *message)
{
    if (s_status_lock != NULL) {
        xSemaphoreTake(s_status_lock, portMAX_DELAY);
    }
    s_status.wifi = s_status.wifi == IOTKIT_LINK_NOT_CONFIGURED
                        ? IOTKIT_LINK_NOT_CONFIGURED
                        : s_status.wifi;
    s_status.mqtt = IOTKIT_LINK_ERROR;
    set_status_message(s_status.mqtt_detail, sizeof(s_status.mqtt_detail),
                       message);
    set_status_message(s_status.last_error, sizeof(s_status.last_error),
                       message);
    set_status_message(s_status.last_event, sizeof(s_status.last_event),
                       "TRANSPORT ERROR");
    if (s_status_lock != NULL) {
        xSemaphoreGive(s_status_lock);
    }
    ESP_LOGE(TAG, "%s", message != NULL ? message : "unspecified error");
}

static bool id_is_valid(const char *id)
{
    if (id == NULL) {
        return false;
    }
    const size_t length = strlen(id);
    if (length == 0 || length > TRANSPORT_MAX_ID_LEN ||
        isspace((unsigned char)id[0]) ||
        isspace((unsigned char)id[length - 1])) {
        return false;
    }
    for (size_t i = 0; i < length; ++i) {
        const unsigned char character = (unsigned char)id[i];
        if (!isalnum(character) && character != '.' && character != '_' &&
            character != ':' && character != '-') {
            return false;
        }
    }
    return true;
}

#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
static void copy_json_detail(const uint8_t *data, size_t length,
                             char *destination, size_t capacity,
                             const char *prefix)
{
    if (destination == NULL || capacity == 0) {
        return;
    }

    char method[IOTKIT_TRANSPORT_DETAIL_LEN] = {0};
    char kind[16] = {0};
    cJSON *root = cJSON_ParseWithLength((const char *)data, length);
    if (root != NULL) {
        const cJSON *kind_item = cJSON_GetObjectItemCaseSensitive(root, "kind");
        const cJSON *payload_item =
            cJSON_GetObjectItemCaseSensitive(root, "payload");
        const cJSON *method_item = cJSON_IsObject(payload_item)
                                       ? cJSON_GetObjectItemCaseSensitive(
                                             payload_item, "method")
                                       : NULL;
        if (cJSON_IsString(kind_item) && kind_item->valuestring != NULL) {
            set_status_message(kind, sizeof(kind), kind_item->valuestring);
        }
        if (cJSON_IsString(method_item) && method_item->valuestring != NULL) {
            set_status_message(method, sizeof(method), method_item->valuestring);
        }
        cJSON_Delete(root);
    }

    if (method[0] != '\0') {
        status_format(destination, capacity, "%s %s", prefix, method);
    } else if (kind[0] != '\0') {
        status_format(destination, capacity, "%s FRAME %s", prefix, kind);
    } else {
        status_format(destination, capacity, "%s FRAME %u", prefix,
                      (unsigned)length);
    }
}
#endif

static void free_rx_assembly(void)
{
    free(s_rx_assembly.data);
    memset(&s_rx_assembly, 0, sizeof(s_rx_assembly));
}

#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
static void report_ffi_error(const char *operation, const iot_device_error *error)
{
    char detail[IOTKIT_TRANSPORT_ERROR_LEN] = {0};
    if (error != NULL && error->message.data != NULL) {
        snprintf(detail, sizeof(detail), "%s: %.*s", operation,
                 (int)(error->message.len < sizeof(detail) - 1
                           ? error->message.len
                           : sizeof(detail) - 1),
                 (const char *)error->message.data);
    } else {
        snprintf(detail, sizeof(detail), "%s FAILED", operation);
    }
    set_error(detail);
    if (error != NULL) {
        iot_device_free_string(error->message);
    }
}

static bool attach_ffi(void)
{
    cJSON *root = cJSON_CreateObject();
    cJSON *target = cJSON_CreateObject();
    if (root == NULL || target == NULL) {
        cJSON_Delete(root);
        cJSON_Delete(target);
        set_error("FFI CONFIG OUT OF MEMORY");
        return false;
    }

    cJSON_AddStringToObject(root, "device_id", CONFIG_IOTKIT_MQTT_DEVICE_ID);
    cJSON_AddStringToObject(target, "role", "client");
    cJSON_AddStringToObject(target, "id", CONFIG_IOTKIT_MQTT_APP_ID);
    cJSON_AddItemToObject(root, "target", target);

    char *config_json = cJSON_PrintUnformatted(root);
    cJSON_Delete(root);
    if (config_json == NULL) {
        set_error("FFI CONFIG SERIALIZE FAILED");
        return false;
    }

    iot_device_error error = {0};
    xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
    s_device = iot_device_new(config_json, &error);
    if (s_device == NULL) {
        report_ffi_error("FFI INIT", &error);
    } else if (error.message.data != NULL) {
        iot_device_free_string(error.message);
    }
    xSemaphoreGive(s_ffi_lock);
    cJSON_free(config_json);

    if (s_device == NULL) {
        return false;
    }

    xSemaphoreTake(s_status_lock, portMAX_DELAY);
    s_status.ffi_attached = true;
    xSemaphoreGive(s_status_lock);
    return true;
}
#endif

static void set_link_state(bool wifi, iotkit_link_state_t state,
                           const char *detail)
{
    xSemaphoreTake(s_status_lock, portMAX_DELAY);
    if (wifi) {
        s_status.wifi = state;
        if (detail != NULL) {
            set_status_message(s_status.wifi_detail,
                               sizeof(s_status.wifi_detail), detail);
        }
    } else {
        s_status.mqtt = state;
        if (detail != NULL) {
            set_status_message(s_status.mqtt_detail,
                               sizeof(s_status.mqtt_detail), detail);
        }
    }
    xSemaphoreGive(s_status_lock);
}

static const char *wifi_disconnect_reason(int reason)
{
    switch (reason) {
    case WIFI_REASON_NO_AP_FOUND:
    case WIFI_REASON_NO_AP_FOUND_W_COMPATIBLE_SECURITY:
    case WIFI_REASON_NO_AP_FOUND_IN_AUTHMODE_THRESHOLD:
        return "CONNECT FAILED (NO AP)";
    case WIFI_REASON_AUTH_FAIL:
    case WIFI_REASON_HANDSHAKE_TIMEOUT:
        return "CONNECT FAILED (AUTH)";
    case WIFI_REASON_BEACON_TIMEOUT:
        return "CONNECTION LOST";
    case WIFI_REASON_CONNECTION_FAIL:
    default:
        return "WIFI DISCONNECTED";
    }
}

static void wifi_event_handler(void *arg, esp_event_base_t event_base,
                               int32_t event_id, void *event_data)
{
    (void)arg;
    if (event_base == WIFI_EVENT && event_id == WIFI_EVENT_STA_START) {
        transport_set_event("WIFI STARTED");
    } else if (event_base == WIFI_EVENT &&
               event_id == WIFI_EVENT_STA_DISCONNECTED) {
        const wifi_event_sta_disconnected_t *event =
            (const wifi_event_sta_disconnected_t *)event_data;
        const int reason = event != NULL ? event->reason : 0;
        const char *detail = wifi_disconnect_reason(reason);

        set_link_state(true, IOTKIT_LINK_OFFLINE, detail);
        set_link_state(false, IOTKIT_LINK_OFFLINE, "WIFI DISCONNECTED");
        xSemaphoreTake(s_status_lock, portMAX_DELAY);
        s_status.ip_address[0] = '\0';
        xSemaphoreGive(s_status_lock);
        transport_set_event("WIFI DISCONNECTED");
        ESP_LOGW(TAG, "WiFi disconnected reason=%d", reason);
        xEventGroupClearBits(s_network_events, WIFI_GOT_IP_BIT);
        xEventGroupSetBits(s_network_events, WIFI_DISCONNECTED_BIT);
    }
}

static void ip_event_handler(void *arg, esp_event_base_t event_base,
                             int32_t event_id, void *event_data)
{
    (void)arg;
    if (event_base != IP_EVENT || event_id != IP_EVENT_STA_GOT_IP ||
        event_data == NULL) {
        return;
    }

    const ip_event_got_ip_t *event = (const ip_event_got_ip_t *)event_data;
    char address[IOTKIT_TRANSPORT_IP_LEN] = {0};
    snprintf(address, sizeof(address), IPSTR, IP2STR(&event->ip_info.ip));

    xSemaphoreTake(s_status_lock, portMAX_DELAY);
    s_status.wifi = IOTKIT_LINK_ONLINE;
    set_status_message(s_status.ip_address, sizeof(s_status.ip_address),
                       address);
    snprintf(s_status.wifi_detail, sizeof(s_status.wifi_detail), "IP %s",
             address);
    xSemaphoreGive(s_status_lock);
    transport_set_event("WIFI GOT IP");
    xEventGroupClearBits(s_network_events, WIFI_DISCONNECTED_BIT);
    xEventGroupSetBits(s_network_events, WIFI_GOT_IP_BIT);
}

static void mqtt_record_error(const char *context,
                              const esp_mqtt_event_handle_t event)
{
    char detail[IOTKIT_TRANSPORT_ERROR_LEN] = {0};
    if (event != NULL && event->error_handle != NULL) {
        const esp_mqtt_error_codes_t *error = event->error_handle;
        snprintf(detail, sizeof(detail), "%s TYPE %d TLS 0x%x SOCK %d",
                 context, (int)error->error_type,
                 (unsigned)error->esp_tls_last_esp_err,
                 (int)error->esp_tls_stack_err);
    } else {
        snprintf(detail, sizeof(detail), "%s", context);
    }
    set_error(detail);
}

static void mqtt_event_handler(void *arg, esp_event_base_t event_base,
                               int32_t event_id, void *event_data)
{
    (void)arg;
    (void)event_base;
    esp_mqtt_event_handle_t event = (esp_mqtt_event_handle_t)event_data;
    if (event == NULL) {
        return;
    }

    switch ((esp_mqtt_event_id_t)event_id) {
    case MQTT_EVENT_CONNECTED: {
        set_link_state(false, IOTKIT_LINK_ONLINE, "BROKER CONNECTED");
        xSemaphoreTake(s_status_lock, portMAX_DELAY);
        s_status.last_error[0] = '\0';
        xSemaphoreGive(s_status_lock);
        transport_set_event("MQTT CONNECTED");
        int message_id = esp_mqtt_client_subscribe(s_mqtt, s_down_topic, 1);
        if (message_id < 0) {
            mqtt_record_error("MQTT SUBSCRIBE FAILED", event);
        }
        break;
    }
    case MQTT_EVENT_DISCONNECTED:
        set_link_state(false, IOTKIT_LINK_OFFLINE, "MQTT DISCONNECTED");
        transport_set_event("MQTT DISCONNECTED");
        free_rx_assembly();
        break;
    case MQTT_EVENT_ERROR:
        mqtt_record_error("MQTT ERROR", event);
        break;
    case MQTT_EVENT_DATA:
        if (event->data == NULL || event->data_len < 0 ||
            event->total_data_len <= 0 ||
            event->total_data_len > CONFIG_IOTKIT_TRANSPORT_MAX_FRAME_BYTES ||
            event->current_data_offset < 0 ||
            event->current_data_offset > event->total_data_len ||
            event->data_len > event->total_data_len -
                                event->current_data_offset) {
            set_error("MQTT FRAME LENGTH INVALID");
            free_rx_assembly();
            break;
        }

        if (event->current_data_offset == 0) {
            if (s_rx_assembly.data != NULL) {
                set_error("MQTT FRAME INTERRUPTED");
                free_rx_assembly();
            }
            if (event->topic != NULL &&
                ((size_t)event->topic_len != strlen(s_down_topic) ||
                 strncmp(event->topic, s_down_topic,
                         (size_t)event->topic_len) != 0)) {
                set_error("MQTT DOWN TOPIC MISMATCH");
                break;
            }

            s_rx_assembly.data = malloc((size_t)event->total_data_len + 1);
            if (s_rx_assembly.data == NULL) {
                set_error("MQTT FRAME OUT OF MEMORY");
                break;
            }
            s_rx_assembly.expected = (size_t)event->total_data_len;
            s_rx_assembly.msg_id = event->msg_id;
        } else if (s_rx_assembly.data == NULL ||
                   s_rx_assembly.msg_id != event->msg_id ||
                   s_rx_assembly.expected !=
                       (size_t)event->total_data_len ||
                   s_rx_assembly.received !=
                       (size_t)event->current_data_offset) {
            set_error("MQTT FRAME REASSEMBLY FAILED");
            free_rx_assembly();
            break;
        }

        memcpy(s_rx_assembly.data + (size_t)event->current_data_offset,
               event->data, (size_t)event->data_len);
        s_rx_assembly.received += (size_t)event->data_len;
        if (s_rx_assembly.received == s_rx_assembly.expected) {
            s_rx_assembly.data[s_rx_assembly.expected] = '\0';
            rx_frame_t frame = {
                .data = s_rx_assembly.data,
                .length = s_rx_assembly.expected,
            };
            if (transport_feed_rx(frame.data, frame.length) != ESP_OK) {
                set_error("MQTT RX QUEUE FULL");
                free(frame.data);
            }
            memset(&s_rx_assembly, 0, sizeof(s_rx_assembly));
        }
        break;
    case MQTT_EVENT_SUBSCRIBED:
        transport_set_event("MQTT SUBSCRIBED");
        break;
    case MQTT_EVENT_PUBLISHED:
        break;
    case MQTT_EVENT_BEFORE_CONNECT:
        set_link_state(false, IOTKIT_LINK_CONNECTING, "CONNECTING");
        transport_set_event("MQTT CONNECTING");
        break;
    default:
        break;
    }
}

static esp_err_t start_network(void)
{
    s_network_events = xEventGroupCreate();
    if (s_network_events == NULL) {
        return ESP_ERR_NO_MEM;
    }

    esp_err_t err = nvs_flash_init();
    if (err == ESP_ERR_NVS_NO_FREE_PAGES ||
        err == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        err = nvs_flash_erase();
        if (err == ESP_OK) {
            err = nvs_flash_init();
        }
    }
    if (err != ESP_OK) {
        return err;
    }

    err = esp_netif_init();
    if (err != ESP_OK) {
        return err;
    }
    err = esp_event_loop_create_default();
    if (err != ESP_OK && err != ESP_ERR_INVALID_STATE) {
        return err;
    }

    s_station_netif = esp_netif_create_default_wifi_sta();
    if (s_station_netif == NULL) {
        return ESP_FAIL;
    }

    const wifi_init_config_t init_config = WIFI_INIT_CONFIG_DEFAULT();
    err = esp_wifi_init(&init_config);
    if (err != ESP_OK) {
        return err;
    }

    err = esp_event_handler_instance_register(
        WIFI_EVENT, ESP_EVENT_ANY_ID, wifi_event_handler, NULL,
        &s_wifi_handler);
    if (err != ESP_OK) {
        return err;
    }
    err = esp_event_handler_instance_register(
        IP_EVENT, IP_EVENT_STA_GOT_IP, ip_event_handler, NULL, &s_ip_handler);
    if (err != ESP_OK) {
        return err;
    }

    wifi_config_t wifi_config = {0};
    snprintf((char *)wifi_config.sta.ssid, sizeof(wifi_config.sta.ssid), "%s",
             CONFIG_IOTKIT_WIFI_SSID);
    snprintf((char *)wifi_config.sta.password,
             sizeof(wifi_config.sta.password), "%s",
             CONFIG_IOTKIT_WIFI_PASSWORD);
    wifi_config.sta.threshold.authmode = WIFI_AUTH_OPEN;
    wifi_config.sta.pmf_cfg.capable = true;

    err = esp_wifi_set_mode(WIFI_MODE_STA);
    if (err == ESP_OK) {
        err = esp_wifi_set_config(WIFI_IF_STA, &wifi_config);
    }
    if (err == ESP_OK) {
        err = esp_wifi_set_ps(WIFI_PS_NONE);
    }
    if (err != ESP_OK) {
        return err;
    }
    if ((err = esp_wifi_start()) != ESP_OK &&
        err != ESP_ERR_WIFI_NOT_STARTED) {
        return err;
    }

    return ESP_OK;
}

static esp_err_t start_mqtt(void)
{
    if (s_mqtt != NULL) {
        return ESP_OK;
    }

    const esp_mqtt_client_config_t config = {
        .broker.address.uri = CONFIG_IOTKIT_MQTT_BROKER_URI,
        .credentials = {
            .username = s_principal,
            .client_id = s_client_id,
            .authentication = {
                .password = CONFIG_IOTKIT_MQTT_DEVICE_PASSWORD,
            },
        },
        .session = {
            .keepalive = 30,
            .disable_clean_session = false,
        },
        .network = {
            .reconnect_timeout_ms = 5000,
            .timeout_ms = 10000,
            .disable_auto_reconnect = false,
        },
        .buffer = {
            .size = MQTT_WORK_BUFFER_BYTES,
            .out_size = MQTT_WORK_BUFFER_BYTES,
        },
    };

    s_mqtt = esp_mqtt_client_init(&config);
    if (s_mqtt == NULL) {
        set_error("MQTT CLIENT INIT FAILED");
        return ESP_FAIL;
    }
    esp_err_t err =
        esp_mqtt_client_register_event(s_mqtt, ESP_EVENT_ANY_ID,
                                       mqtt_event_handler, NULL);
    if (err == ESP_OK) {
        err = esp_mqtt_client_start(s_mqtt);
    }
    if (err != ESP_OK) {
        esp_mqtt_client_destroy(s_mqtt);
        s_mqtt = NULL;
        set_error("MQTT CLIENT START FAILED");
        return err;
    }

    set_link_state(false, IOTKIT_LINK_CONNECTING, "CONNECTING");
    transport_set_event("MQTT STARTED");
    return ESP_OK;
}

static void stop_mqtt(void)
{
    if (s_mqtt == NULL) {
        return;
    }
    esp_mqtt_client_stop(s_mqtt);
    esp_mqtt_client_destroy(s_mqtt);
    s_mqtt = NULL;
    set_link_state(false, IOTKIT_LINK_OFFLINE, "WIFI LOST");
    free_rx_assembly();
}

static void network_task(void *arg)
{
    (void)arg;

    esp_err_t err = start_network();
    if (err != ESP_OK) {
        set_link_state(true, IOTKIT_LINK_ERROR, "WIFI INIT FAILED");
        ESP_LOGE(TAG, "WiFi initialization failed: %s",
                 esp_err_to_name(err));
        return;
    }

    uint32_t attempt = 0;
    uint32_t retry_ms = WIFI_RETRY_INITIAL_MS;
    while (true) {
        ++attempt;
        const char *ssid = CONFIG_IOTKIT_WIFI_SSID[0] != '\0'
                               ? CONFIG_IOTKIT_WIFI_SSID
                               : "<unset>";
        char detail[IOTKIT_TRANSPORT_DETAIL_LEN] = "CONNECT FAILED";

        if (CONFIG_IOTKIT_WIFI_SSID[0] == '\0') {
            set_link_state(true, IOTKIT_LINK_OFFLINE,
                           "NO SSID CONFIGURED");
            set_status_message(detail, sizeof(detail), "NO SSID CONFIGURED");
        } else {
            xEventGroupClearBits(s_network_events,
                                 WIFI_GOT_IP_BIT | WIFI_DISCONNECTED_BIT);
            set_link_state(true, IOTKIT_LINK_CONNECTING, "CONNECTING");
            ESP_LOGI(TAG, "WiFi connect attempt=%lu ssid=%s",
                     (unsigned long)attempt, ssid);

            err = esp_wifi_connect();
            if (err != ESP_OK) {
                set_status_message(detail, sizeof(detail),
                                   "CONNECT REQUEST FAILED");
            } else {
                EventBits_t bits = xEventGroupWaitBits(
                    s_network_events,
                    WIFI_GOT_IP_BIT | WIFI_DISCONNECTED_BIT, pdFALSE,
                    pdFALSE, pdMS_TO_TICKS(WIFI_CONNECT_TIMEOUT_MS));
                if ((bits & WIFI_GOT_IP_BIT) != 0) {
                    ESP_LOGI(TAG,
                             "WiFi connected attempt=%lu ssid=%s; waiting "
                             "for disconnect",
                             (unsigned long)attempt, ssid);
                    attempt = 0;
                    retry_ms = WIFI_RETRY_INITIAL_MS;
                    xEventGroupWaitBits(s_network_events,
                                        WIFI_DISCONNECTED_BIT, pdFALSE,
                                        pdFALSE, portMAX_DELAY);

                    transport_status_t status;
                    transport_get_status(&status);
                    set_status_message(detail, sizeof(detail),
                                       status.wifi_detail);
                    xEventGroupClearBits(s_network_events,
                                         WIFI_DISCONNECTED_BIT);
                    ESP_LOGW(TAG,
                             "WiFi link lost ssid=%s result=%s "
                             "retry_in_ms=%lu",
                             ssid, detail, (unsigned long)retry_ms);
                    vTaskDelay(pdMS_TO_TICKS(retry_ms));
                    continue;
                }
                if ((bits & WIFI_DISCONNECTED_BIT) != 0) {
                    transport_status_t status;
                    transport_get_status(&status);
                    set_status_message(detail, sizeof(detail),
                                       status.wifi_detail);
                    xEventGroupClearBits(s_network_events,
                                         WIFI_DISCONNECTED_BIT);
                } else {
                    set_status_message(detail, sizeof(detail),
                                       "CONNECT TIMEOUT");
                    esp_wifi_disconnect();
                }
            }
        }

        set_link_state(true, IOTKIT_LINK_OFFLINE, detail);
        ESP_LOGW(TAG,
                 "WiFi attempt=%lu ssid=%s result=%s retry_in_ms=%lu",
                 (unsigned long)attempt, ssid, detail,
                 (unsigned long)retry_ms);
        vTaskDelay(pdMS_TO_TICKS(retry_ms));
        if (retry_ms >= WIFI_RETRY_MAX_MS / 2U) {
            retry_ms = WIFI_RETRY_MAX_MS;
        } else {
            retry_ms *= 2U;
        }
    }
}

#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
static esp_err_t poll_tx_frames(void)
{
    for (size_t count = 0; count < RX_QUEUE_DEPTH; ++count) {
        iot_device_bytes frame = {0};
        iot_device_error error = {0};
        xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
        const bool available = iot_device_poll_tx(s_device, &frame, &error);
        xSemaphoreGive(s_ffi_lock);

        if (!available) {
            if (error.code != IOT_DEVICE_STATUS_OK) {
                xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
                report_ffi_error("FFI POLL TX", &error);
                xSemaphoreGive(s_ffi_lock);
                return ESP_FAIL;
            }
            return ESP_OK;
        }

        char detail[IOTKIT_TRANSPORT_DETAIL_LEN] = {0};
        copy_json_detail(frame.data, frame.len, detail, sizeof(detail), "RESP");

        int message_id = -1;
        if (s_mqtt != NULL) {
            message_id = esp_mqtt_client_enqueue(
                s_mqtt, s_up_topic, (const char *)frame.data, frame.len, 1,
                false, true);
        }
        xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
        iot_device_free_string(frame);
        xSemaphoreGive(s_ffi_lock);

        if (message_id < 0) {
            set_error("MQTT TX ENQUEUE FAILED");
            return ESP_FAIL;
        }

        xSemaphoreTake(s_status_lock, portMAX_DELAY);
        ++s_status.tx_frames;
        set_status_message(s_status.last_response,
                           sizeof(s_status.last_response), detail);
        set_status_message(s_status.last_event, sizeof(s_status.last_event),
                           "FRAME PUBLISHED");
        xSemaphoreGive(s_status_lock);
    }
    return ESP_OK;
}

static void pump_ffi(void)
{
    if (s_device == NULL) {
        return;
    }

    bool fed_any = false;
    rx_frame_t incoming = {0};
    while (xQueueReceive(s_rx_queue, &incoming, 0) == pdTRUE) {
        iot_device_error error = {0};
        xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
        const bool accepted =
            iot_device_feed_rx(s_device, incoming.data, incoming.length,
                               &error);
        xSemaphoreGive(s_ffi_lock);
        if (!accepted) {
            xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
            report_ffi_error("FFI FEED RX", &error);
            xSemaphoreGive(s_ffi_lock);
        } else {
            char detail[IOTKIT_TRANSPORT_DETAIL_LEN] = {0};
            copy_json_detail(incoming.data, incoming.length, detail,
                             sizeof(detail), "CMD");
            xSemaphoreTake(s_status_lock, portMAX_DELAY);
            ++s_status.rx_frames;
            set_status_message(s_status.last_command,
                               sizeof(s_status.last_command), detail);
            set_status_message(s_status.last_event,
                               sizeof(s_status.last_event), "FRAME RECEIVED");
            xSemaphoreGive(s_status_lock);
            fed_any = true;
        }
        free(incoming.data);
        incoming = (rx_frame_t){0};
    }

    iot_device_error error = {0};
    xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
    const bool ticked = iot_device_tick(
        s_device, (uint64_t)esp_timer_get_time() / 1000ULL, &error);
    xSemaphoreGive(s_ffi_lock);
    if (!ticked) {
        xSemaphoreTake(s_ffi_lock, portMAX_DELAY);
        report_ffi_error("FFI TICK", &error);
        xSemaphoreGive(s_ffi_lock);
        return;
    }

    if (fed_any || s_mqtt != NULL) {
        poll_tx_frames();
    }
}
#endif

esp_err_t transport_init(void)
{
    if (s_transport_initialized) {
        return ESP_OK;
    }

    s_status_lock = xSemaphoreCreateMutex();
    s_ffi_lock = xSemaphoreCreateMutex();
    s_rx_queue = xQueueCreate(RX_QUEUE_DEPTH, sizeof(rx_frame_t));
    if (s_status_lock == NULL || s_ffi_lock == NULL || s_rx_queue == NULL) {
        return ESP_ERR_NO_MEM;
    }

    memset(&s_status, 0, sizeof(s_status));
    s_status.wifi = IOTKIT_LINK_OFFLINE;
    s_status.mqtt = IOTKIT_LINK_NOT_CONFIGURED;
    set_status_message(s_status.wifi_detail, sizeof(s_status.wifi_detail),
                       CONFIG_IOTKIT_WIFI_SSID[0] != '\0'
                           ? "WAITING FOR NETWORK"
                           : "NO SSID CONFIGURED");
    set_status_message(s_status.mqtt_detail, sizeof(s_status.mqtt_detail),
                       CONFIG_IOTKIT_MQTT_BROKER_URI[0] != '\0'
                           ? "WAITING FOR WIFI"
                           : "BROKER NOT CONFIGURED");
    transport_set_event("RUNTIME READY");

    if (!id_is_valid(CONFIG_IOTKIT_MQTT_DEVICE_ID) ||
        !id_is_valid(CONFIG_IOTKIT_MQTT_APP_ID)) {
        set_error("MQTT ID INVALID");
        return ESP_ERR_INVALID_ARG;
    }

    snprintf(s_down_topic, sizeof(s_down_topic), "iot/%s/down",
             CONFIG_IOTKIT_MQTT_DEVICE_ID);
    snprintf(s_up_topic, sizeof(s_up_topic), "iot/%s/up",
             CONFIG_IOTKIT_MQTT_DEVICE_ID);
    snprintf(s_principal, sizeof(s_principal), "device:%s",
             CONFIG_IOTKIT_MQTT_DEVICE_ID);
    snprintf(s_client_id, sizeof(s_client_id), "device-%s",
             CONFIG_IOTKIT_MQTT_DEVICE_ID);
    s_mqtt_configured = CONFIG_IOTKIT_MQTT_BROKER_URI[0] != '\0';

#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
    if (!attach_ffi()) {
        return ESP_FAIL;
    }
#else
    ESP_LOGW(TAG, "iot-device FFI is disabled in this build");
    s_status.mqtt = IOTKIT_LINK_NOT_CONFIGURED;
    set_status_message(s_status.mqtt_detail, sizeof(s_status.mqtt_detail),
                       "FFI DISABLED");
    return ESP_ERR_NOT_SUPPORTED;
#endif

    if (!s_mqtt_configured) {
        ESP_LOGW(TAG, "MQTT broker URI is not configured");
        set_link_state(false, IOTKIT_LINK_NOT_CONFIGURED,
                       "BROKER NOT CONFIGURED");
    }
    if (CONFIG_IOTKIT_WIFI_SSID[0] == '\0') {
        ESP_LOGW(TAG,
                 "WiFi SSID is not configured; network worker will report "
                 "NO SSID CONFIGURED without connecting");
    }

    s_transport_initialized = true;
    ESP_LOGI(TAG, "device_id=%s app_id=%s principal=%s up=%s down=%s",
             CONFIG_IOTKIT_MQTT_DEVICE_ID, CONFIG_IOTKIT_MQTT_APP_ID,
             s_principal, s_up_topic, s_down_topic);
    return ESP_OK;
}

esp_err_t transport_start_network(void)
{
    if (!s_transport_initialized) {
        return ESP_ERR_INVALID_STATE;
    }
    if (s_network_task != NULL) {
        return ESP_OK;
    }

    if (xTaskCreate(network_task, "wifi-mgr", WIFI_TASK_STACK_BYTES, NULL, 4,
                    &s_network_task) != pdPASS) {
        s_network_task = NULL;
        set_link_state(true, IOTKIT_LINK_ERROR, "WIFI TASK START FAILED");
        return ESP_ERR_NO_MEM;
    }

    ESP_LOGI(TAG, "network worker started after status page render");
    return ESP_OK;
}

void transport_get_status(transport_status_t *status)
{
    if (status == NULL) {
        return;
    }
    if (s_status_lock == NULL) {
        memset(status, 0, sizeof(*status));
        return;
    }
    xSemaphoreTake(s_status_lock, portMAX_DELAY);
    *status = s_status;
    xSemaphoreGive(s_status_lock);
}

const char *transport_link_text(iotkit_link_state_t state)
{
    switch (state) {
    case IOTKIT_LINK_NOT_CONFIGURED:
        return "NOT CONFIGURED";
    case IOTKIT_LINK_OFFLINE:
        return "NOT CONNECTED";
    case IOTKIT_LINK_CONNECTING:
        return "CONNECTING";
    case IOTKIT_LINK_ONLINE:
        return "ONLINE";
    case IOTKIT_LINK_ERROR:
        return "ERROR";
    default:
        return "UNKNOWN";
    }
}

void transport_note_touch_press(int16_t x, int16_t y)
{
    if (s_status_lock == NULL) {
        return;
    }
    char event[IOTKIT_TRANSPORT_EVENT_LEN];
    xSemaphoreTake(s_status_lock, portMAX_DELAY);
    ++s_status.touch_count;
    snprintf(event, sizeof(event), "TOUCH %lu PRESS %d,%d",
             (unsigned long)s_status.touch_count, x, y);
    xSemaphoreGive(s_status_lock);
    transport_set_event(event);
}

void transport_note_touch_release(void)
{
    if (s_status_lock == NULL) {
        return;
    }
    char event[IOTKIT_TRANSPORT_EVENT_LEN];
    xSemaphoreTake(s_status_lock, portMAX_DELAY);
    snprintf(event, sizeof(event), "TOUCH %lu RELEASE",
             (unsigned long)s_status.touch_count);
    xSemaphoreGive(s_status_lock);
    transport_set_event(event);
}

void transport_set_event(const char *event)
{
    if (s_status_lock == NULL) {
        return;
    }
    xSemaphoreTake(s_status_lock, portMAX_DELAY);
    if (event == NULL) {
        s_status.last_event[0] = '\0';
    } else {
        snprintf(s_status.last_event, sizeof(s_status.last_event), "%s",
                 event);
    }
    xSemaphoreGive(s_status_lock);
}

void transport_tick(void)
{
    if (!s_transport_initialized) {
        return;
    }

    EventBits_t bits =
        s_network_events != NULL ? xEventGroupGetBits(s_network_events) : 0;

    if ((bits & WIFI_GOT_IP_BIT) == 0 && s_mqtt != NULL) {
        stop_mqtt();
        transport_set_event("WIFI LOST MQTT STOPPED");
    }

    if ((bits & WIFI_GOT_IP_BIT) != 0 && s_mqtt_configured &&
        s_mqtt == NULL) {
        start_mqtt();
    }

#ifdef CONFIG_IOT_DEVICE_FFI_ENABLED
    pump_ffi();
#endif
}

esp_err_t transport_feed_rx(const uint8_t *data, size_t length)
{
#ifndef CONFIG_IOT_DEVICE_FFI_ENABLED
    (void)data;
    (void)length;
    return ESP_ERR_NOT_SUPPORTED;
#else
    if (data == NULL || length == 0 || s_rx_queue == NULL) {
        return ESP_ERR_INVALID_ARG;
    }
    if (length > CONFIG_IOTKIT_TRANSPORT_MAX_FRAME_BYTES) {
        return ESP_ERR_INVALID_SIZE;
    }

    rx_frame_t frame = {
        .data = malloc(length),
        .length = length,
    };
    if (frame.data == NULL) {
        return ESP_ERR_NO_MEM;
    }
    memcpy(frame.data, data, length);
    if (xQueueSend(s_rx_queue, &frame, 0) != pdTRUE) {
        free(frame.data);
        return ESP_ERR_NO_MEM;
    }
    return ESP_OK;
#endif
}
