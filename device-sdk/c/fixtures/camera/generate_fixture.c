#include <stdio.h>
#include <stdlib.h>

enum { WIDTH = 500, HEIGHT = 300 };

static void pixel(int x, int y, unsigned char rgb[3]) {
    int grid = x % 50 == 0 || y % 50 == 0;
    int border = x < 3 || y < 3 || x >= WIDTH - 3 || y >= HEIGHT - 3;
    int card = x >= 150 && x < 350 && y >= 95 && y < 205;
    int card_edge = card && (x < 154 || x >= 346 || y < 99 || y >= 201);
    int marker = ((x - 25) * (x - 25) + (y - 25) * (y - 25) < 144) ||
                 ((x - 475) * (x - 475) + (y - 25) * (y - 25) < 144) ||
                 ((x - 25) * (x - 25) + (y - 275) * (y - 275) < 144) ||
                 ((x - 475) * (x - 475) + (y - 275) * (y - 275) < 144);
    rgb[0] = 232;
    rgb[1] = 223;
    rgb[2] = 202;
    if (grid) {
        rgb[0] = 128;
        rgb[1] = 116;
        rgb[2] = 94;
    }
    if (card) {
        rgb[0] = 247;
        rgb[1] = 243;
        rgb[2] = 232;
    }
    if (card_edge || border) {
        rgb[0] = 42;
        rgb[1] = 41;
        rgb[2] = 37;
    }
    if (marker) {
        rgb[0] = (unsigned char)(40 + x % 180);
        rgb[1] = (unsigned char)(45 + y % 160);
        rgb[2] = (unsigned char)(180 - (x + y) % 100);
    }
}

int main(int argc, char **argv) {
    FILE *out;
    int x;
    int y;
    if (argc != 2) return 2;
    out = fopen(argv[1], "wb");
    if (out == NULL) return 3;
    if (fprintf(out, "P6\n%d %d\n255\n", WIDTH, HEIGHT) < 0) return 4;
    for (y = 0; y < HEIGHT; y++) {
        for (x = 0; x < WIDTH; x++) {
            unsigned char rgb[3];
            pixel(x, y, rgb);
            if (fwrite(rgb, 1, sizeof(rgb), out) != sizeof(rgb)) return 5;
        }
    }
    return fclose(out) == 0 ? 0 : 6;
}
