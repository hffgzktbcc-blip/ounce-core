// Parses stdin PASSES times with simdjson, walks every value, and prints a digest of what it read.
// Usage: sj_loop PASSES [ndjson] < file.json
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <iterator>
#include <string>

#include "simdjson.h"

using namespace simdjson;

static void walk(dom::element e, uint64_t &sum, uint64_t &values) {
  values++;
  switch (e.type()) {
    case dom::element_type::ARRAY:
      for (auto x : dom::array(e)) walk(x, sum, values);
      break;
    case dom::element_type::OBJECT:
      for (auto field : dom::object(e)) {
        sum += field.key.size();
        walk(field.value, sum, values);
      }
      break;
    case dom::element_type::STRING:
      sum += std::string_view(e).size();
      break;
    case dom::element_type::INT64:
      sum += static_cast<uint64_t>(int64_t(e));
      break;
    case dom::element_type::UINT64:
      sum += uint64_t(e);
      break;
    case dom::element_type::DOUBLE: {
      double d = double(e);
      uint64_t bits;
      std::memcpy(&bits, &d, sizeof bits);
      sum += bits;
      break;
    }
    default:
      sum += 1;
      break;
  }
}

int main(int argc, char **argv) {
  if (argc < 2) return 2;
  const int passes = std::atoi(argv[1]);
  const bool many = argc > 2 && std::string(argv[2]) == "ndjson";
  const std::string input((std::istreambuf_iterator<char>(std::cin)), {});
  const padded_string json(input);
  dom::parser parser;
  uint64_t sum = 0, values = 0;
  for (int pass = 0; pass < passes; pass++) {
    if (many) {
      dom::document_stream stream;
      if (parser.parse_many(json).get(stream)) return 1;
      for (auto item : stream) {
        dom::element doc;
        if (item.get(doc)) return 1;
        walk(doc, sum, values);
      }
    } else {
      dom::element doc;
      if (parser.parse(json).get(doc)) return 1;
      walk(doc, sum, values);
    }
  }
  std::printf("passes=%d values=%llu sum=%llu\n", passes, static_cast<unsigned long long>(values),
              static_cast<unsigned long long>(sum));
  return values == 0;
}
