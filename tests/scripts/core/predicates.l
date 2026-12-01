(list (nil? nil) (some? false) (boolean? true) (integer? 1) (uint? 1u)
      (float? 1.5) (string? "s") (char? #\a) (symbol? 'x) (keyword? :k)
      (cons? (list 1)) (vector? @[1]) (tuple? [1]) (map? @{}) (struct? {})
      (buffer? (buffer 1)) (function? (fn [] 1)) (number? 2) (number? "x"))
